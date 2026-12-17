//! Records no server writes, against the server's own loader and cleaning: nesting at the limit of the decoder, every
//! string form of a key, keys and records that stand twice, a key beside an alias of it.
use super::metadata_hostile_bodies::{Entry, FORMS, bin, list, map, map_as, nested, nil, number, text, uuid};
use super::metadata_loading::{agree, reads_agree, versions_map, wrapped};
use super::metadata_port::{DIR_A, agree as same_cleaning, block, framed, object_record, open};
use super::*;

/// The inline section of the version id, the null version and a name nobody refers to.
fn section() -> Vec<u8> {
    let entry = |name: &str| [text(name), bin(b"x")].concat();
    let entries = [entry(VERSION_B), entry("null"), entry("gone")].concat();
    [vec![1, 0x83], entries].concat()
}

fn held<'a>() -> Vec<Entry<'a>> {
    vec![("ID", uuid(VERSION_B)), ("DDir", uuid(DIR_A))]
}

fn version<'a>(kind: i64, record: &'a str, value: Vec<u8>) -> Vec<Entry<'a>> {
    vec![("Type", number(kind)), (record, value), ("v", number(1_710_000_000))]
}

/// The header the server writes for an object version.
fn header(drive: &XlStorage) -> Vec<u8> {
    object_record(drive, |_| {}).0
}

fn indexed(drive: &XlStorage, form: u8, body: &[u8]) -> Vec<u8> {
    let record = (header(drive), body.to_vec());
    framed(3, &block(form, &[record]), &section())
}

#[tokio::test]
async fn an_unknown_field_nested_up_to_the_limit_loses_nothing() {
    let (drive, dir) = open("hostile-nesting").await;
    for depth in 995..=1003 {
        for maps in [false, true] {
            let unknown = ("other", nested(depth, maps));
            let inside = map(&[vec![unknown.clone()], held()].concat());
            let beside = [vec![unknown], version(1, "V2Obj", map(&held()))].concat();
            for body in [map(&version(1, "V2Obj", inside)), map(&beside)] {
                let case = format!("depth {depth}, maps {maps}");
                reads_agree(drive.host.xl_meta_settings(), &indexed(&drive, 3, &body), &case);
                same_cleaning(&drive, &dir, &indexed(&drive, 3, &body), &case).await;
            }
        }
    }
}

fn compressed<'a>() -> Vec<Entry<'a>> {
    let key = "x-s3lite-Internal-compression";
    let system = map(&[(key, bin(b"klauspost/compress/s2"))]);
    let sizes = list(&[number(1), number(10 << 20)]);
    let indexes = list(&[bin(b"one"), bin(b"two")]);
    [
        held(),
        vec![("PartASizes", sizes), ("PartIdx", indexes), ("MetaSys", system)],
    ]
    .concat()
}

#[tokio::test]
async fn every_string_form_of_a_key_is_judged_as_before() {
    let (drive, dir) = open("hostile-keys").await;
    let names = ["Type", "V2Obj", "v", "ID", "DDir", "PartASizes", "PartIdx", "MetaSys"];
    for form in FORMS {
        for one in names.map(Some).into_iter().chain([None]) {
            let chosen = |name: &str| if one.is_none_or(|one| one == name) { form } else { 0 };
            for kind in [1, 9] {
                let object = map_as(chosen, &compressed());
                let body = map_as(chosen, &version(kind, "V2Obj", object));
                let case = format!("form {form:#x} of {one:?}, type {kind}");
                for bodies in [2, 3] {
                    let record = indexed(&drive, bodies, &body);
                    agree(&drive, &record, &case);
                    same_cleaning(&drive, &dir, &record, &case).await;
                }
            }
        }
    }
}

/// Bodies in which a record or a field of it stands twice, the later one saying less or nothing.
fn twice() -> Vec<Vec<u8>> {
    let full = map(&[held(), vec![("EcM", number(4)), ("EcN", number(2))]].concat());
    let less = [map(&[("Size", number(3))]), map(&[("DDir", uuid(DIR_A))]), nil()];
    let mut found = Vec::new();
    for later in less {
        let mut body = version(1, "V2Obj", full.clone());
        body.insert(2, ("V2Obj", later));
        found.push(map(&body));
    }
    let fields = [held(), vec![("ID", uuid(VERSION_A)), ("DDir", uuid(STRAY_DIR))]].concat();
    found.push(map(&version(1, "V2Obj", map(&fields))));
    let time = |value: &str| {
        map(&[
            ("MTime", number(1)),
            ("MetaSys", map(&[("note", bin(value.as_bytes()))])),
        ])
    };
    let mut marker = version(2, "DelObj", time("first"));
    marker.insert(2, ("DelObj", map(&[("ID", uuid(VERSION_B))])));
    found.push(map(&marker));
    let mut form = version(3, "V1Obj", map(&[("DataDir", text(DIR_A))]));
    form.insert(2, ("V1Obj", map(&[("Format", text("xl"))])));
    found.push(map(&form));
    found
}

#[tokio::test]
async fn a_record_that_stands_twice_is_the_later_one() {
    let (drive, dir) = open("hostile-twice").await;
    for (at, body) in twice().iter().enumerate() {
        let case = format!("body {at}");
        let record = indexed(&drive, 3, body);
        agree(&drive, &record, &case);
        same_cleaning(&drive, &dir, &record, &case).await;
        let first = map(&version(1, "V2Obj", map(&held())));
        let older = wrapped(2, &versions_map(&[first, body.clone()]), &section());
        agree(&drive, &older, &case);
        same_cleaning(&drive, &dir, &older, &case).await;
    }
}

/// Every order of a key spelled as the server looks it up and of aliases of it.
fn aliased<'a>(name: &str, values: [&[u8]; 3]) -> Vec<Vec<(String, Vec<u8>)>> {
    let keys = ["x-minio-internal-", "x-other-internal-", "x-s3lite-internal-"];
    let orders = [[0, 1, 2], [2, 0, 1], [1, 2, 0], [0, 2, 1], [1, 0, 2], [2, 1, 0]];
    let entry = |at: usize| (format!("{}{name}", keys[at]), bin(values[at]));
    let mut found: Vec<Vec<_>> = orders.iter().map(|order| order.map(entry).to_vec()).collect();
    found.push(vec![entry(0), entry(1)]);
    found.push(vec![entry(1), entry(0)]);
    found
}

fn system(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let entries: Vec<Entry<'_>> = entries
        .iter()
        .map(|(key, value)| (key.as_str(), value.clone()))
        .collect();
    map(&entries)
}

fn judged(drive: &XlStorage, body: &[u8], case: &str) {
    for bodies in [0, 1, 2] {
        agree(drive, &indexed(drive, bodies, body), case);
    }
    agree(drive, &wrapped(2, &versions_map(&[body.to_vec()]), &[]), case);
}

#[tokio::test]
async fn a_key_beside_its_alias_is_looked_up_as_before() {
    let (drive, _dir) = open("hostile-alias").await;
    let times: [&[u8]; 3] = [
        b"2024-01-02T03:04:05+02:00",
        b"2024-02-02T03:04:05+03:00",
        b"2016-12-31T23:59:60.5+00:00",
    ];
    for name in ["replication-timestamp", "replica-timestamp"] {
        for entries in aliased(name, times) {
            let marker = map(&[("MTime", number(1)), ("MetaSys", system(&entries))]);
            judged(&drive, &map(&version(2, "DelObj", marker)), &format!("{entries:?}"));
        }
    }
    for entries in aliased("transition-status", [b"complete", b"pending", b"other"]) {
        for values in [entries.clone(), entries.iter().rev().cloned().collect()] {
            let object = map(&[held(), vec![("MetaSys", system(&values))]].concat());
            judged(&drive, &map(&version(1, "V2Obj", object)), &format!("{values:?}"));
        }
    }
}

#[tokio::test]
async fn a_repair_that_changes_the_type_of_a_header_is_followed_by_the_next() {
    let (drive, _dir) = open("hostile-kind").await;
    let time = bin(b"2024-01-02T03:04:05+02:00");
    let system = map(&[("x-s3lite-internal-replica-timestamp", time)]);
    let marker = map(&[("MTime", number(1)), ("MetaSys", system)]);
    let mut body = version(2, "V2Obj", map(&compressed()));
    body.insert(2, ("DelObj", marker));
    judged(&drive, &map(&body), "object header over a delete marker");
}
