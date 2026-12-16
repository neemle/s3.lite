use s3lite_msgp as msgp;

use crate::body::check;

const SECTION: &str = "S3lite";
const INVALID: u8 = 0xc1;

fn map(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let start = msgp::append_map_header(Vec::new(), entries.len() as u32);
    entries.iter().fold(start, |mut out, (key, value)| {
        out = msgp::append_string(out, key);
        out.extend_from_slice(value);
        out
    })
}

fn list(items: &[Vec<u8>]) -> Vec<u8> {
    let start = msgp::append_array_header(Vec::new(), items.len() as u32);
    items.iter().fold(start, |mut out, item| {
        out.extend_from_slice(item);
        out
    })
}

fn number(value: u8) -> Vec<u8> {
    vec![value]
}

fn text() -> Vec<u8> {
    msgp::append_string(Vec::new(), "a")
}

fn blob() -> Vec<u8> {
    msgp::append_bytes(Vec::new(), b"a")
}

fn id() -> Vec<u8> {
    msgp::append_bytes(Vec::new(), &[7; 16])
}

fn time() -> Vec<u8> {
    [&[0xc7, 12, 5][..], &[0; 12]].concat()
}

fn nil() -> Vec<u8> {
    vec![0xc0]
}

fn object() -> Vec<u8> {
    let texts = list(&[text()]);
    map(&[
        ("ID", id()),
        ("DDir", id()),
        ("EcAlgo", number(9)),
        ("EcM", number(0)),
        ("EcN", vec![0xff]),
        ("EcBSize", number(1)),
        ("EcIndex", number(1)),
        ("EcDist", list(&[number(1)])),
        ("CSumAlgo", number(9)),
        ("PartNums", list(&[number(1)])),
        ("PartETags", texts),
        ("PartSizes", list(&[number(1)])),
        ("PartASizes", nil()),
        ("PartIdx", list(&[blob()])),
        ("Size", number(1)),
        ("MTime", number(1)),
        ("MetaSys", map(&[("k", blob())])),
        ("MetaUsr", map(&[("k", text())])),
        ("unknown", list(&[nil()])),
    ])
}

fn marker() -> Vec<u8> {
    map(&[("ID", id()), ("MTime", number(1)), ("MetaSys", map(&[]))])
}

fn first_form() -> Vec<u8> {
    let stat = map(&[
        ("Size", number(1)),
        ("ModTime", time()),
        ("Name", text()),
        ("Dir", vec![0xc2]),
        ("Mode", number(1)),
    ]);
    let checksum = map(&[("PartNumber", number(1)), ("Algorithm", number(1)), ("Hash", blob())]);
    let erasure = map(&[
        ("Algorithm", text()),
        ("DataBlocks", number(1)),
        ("ParityBlocks", number(1)),
        ("BlockSize", number(1)),
        ("Index", number(1)),
        ("Distribution", list(&[number(1)])),
        ("Checksums", list(&[checksum])),
    ]);
    let part = map(&[
        ("e", text()),
        ("n", number(1)),
        ("s", number(1)),
        ("as", number(1)),
        ("mt", time()),
        ("i", blob()),
        ("crc", map(&[("k", text())])),
        ("err", text()),
    ]);
    map(&[
        ("Version", text()),
        ("Format", text()),
        ("Stat", stat),
        ("Erasure", erasure),
        (SECTION, map(&[("Release", text())])),
        ("Meta", map(&[("k", text())])),
        ("Parts", list(&[part])),
        ("VersionID", text()),
        ("DataDir", text()),
    ])
}

fn refusal(record: &[u8]) -> String {
    check(record, SECTION).unwrap_err().to_string()
}

fn path_of(entries: &[(&str, Vec<u8>)]) -> String {
    let words = refusal(&map(entries));
    words.split(" at ").nth(1).unwrap_or_default().to_string()
}

#[test]
fn a_body_with_every_known_field_is_taken() {
    let body = map(&[
        ("Type", number(9)),
        ("V1Obj", first_form()),
        ("V2Obj", object()),
        ("DelObj", marker()),
        ("v", number(1)),
    ]);
    assert!(check(&body, SECTION).is_ok());
}

#[test]
fn absent_records_and_trailing_bytes_are_taken() {
    let mut body = map(&[("V1Obj", nil()), ("V2Obj", nil()), ("DelObj", nil())]);
    body.push(INVALID);
    assert!(check(&body, SECTION).is_ok());
}

#[test]
fn a_refused_field_is_named_by_its_path() {
    let bad = || vec![INVALID];
    assert_eq!(path_of(&[("Type", bad())]), "Type/VersionType");
    assert_eq!(path_of(&[("v", bad())]), "WrittenByVersion");
    let object = |name, value| map(&[(name, value)]);
    let in_object = |name| path_of(&[("V2Obj", object(name, bad()))]);
    assert_eq!(in_object("EcAlgo"), "ObjectV2/ErasureAlgorithm/ErasureAlgo");
    assert_eq!(in_object("CSumAlgo"), "ObjectV2/BitrotChecksumAlgo/ChecksumAlgo");
    for name in [
        "ID",
        "DDir",
        "EcM",
        "EcBSize",
        "EcDist",
        "PartETags",
        "MetaSys",
        "MetaUsr",
    ] {
        assert!(in_object(name).starts_with("ObjectV2/"));
    }
    let marked = path_of(&[("DelObj", object("MetaSys", nil()))]);
    assert_eq!(marked, "DeleteMarker/MetaSys");
}

#[test]
fn the_first_form_is_checked_whatever_the_type_says() {
    let bad = || vec![INVALID];
    let inside = |name: &str, value: Vec<u8>| path_of(&[("Type", number(1)), ("V1Obj", map(&[(name, value)]))]);
    assert_eq!(inside(SECTION, bad()), format!("ObjectV1/{SECTION}"));
    assert_eq!(inside("Stat", map(&[("Dir", bad())])), "ObjectV1/Stat/Dir");
    assert_eq!(inside("Stat", map(&[("ModTime", bad())])), "ObjectV1/Stat/ModTime");
    assert_eq!(inside("Stat", map(&[("Mode", bad())])), "ObjectV1/Stat/Mode");
    let checksum = list(&[map(&[("Algorithm", bad())])]);
    let checksums = map(&[("Checksums", checksum)]);
    assert_eq!(inside("Erasure", checksums), "ObjectV1/Erasure/Checksums/Algorithm");
    let parts = list(&[map(&[("crc", bad())])]);
    assert_eq!(inside("Parts", parts), "ObjectV1/Parts/Checksums");
}

#[test]
fn a_container_that_is_not_one_is_refused() {
    for record in [vec![INVALID], vec![0x81], vec![0x81, 0xa1, b'x', INVALID]] {
        assert!(check(&record, SECTION).is_err());
    }
    let broken = [("PartNums", nil()), ("MetaUsr", vec![0x81, INVALID])];
    for (name, value) in broken {
        assert!(check(&map(&[("V2Obj", map(&[(name, value)]))]), SECTION).is_err());
    }
}
