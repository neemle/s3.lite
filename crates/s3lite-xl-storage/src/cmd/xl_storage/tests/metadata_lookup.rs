//! What the server looks up while it derives a header or repairs a version: the date of a restored copy, and its own
//! spelling of an internal key on a drive that writes the spelling of another vendor.
use super::metadata_hostile_bodies::{Entry, bin, map, number, text, uuid};
use super::metadata_loading::{agree, agree_under, versions_map, wrapped};
use super::metadata_port::{DIR_A, block, framed, object_record, open};
use super::*;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_kernel::domain::kernel::vendor::Vendor;
use s3lite_types::cmd::XlMetaSettings;

fn version<'a>(kind: i64, record: &'a str, value: Vec<u8>) -> Vec<u8> {
    map(&[("Type", number(kind)), (record, value), ("v", number(1_710_000_000))])
}

fn restored(date: &str) -> Vec<u8> {
    let system = map(&[("x-s3lite-internal-transition-status", bin(b"complete"))]);
    let value = format!("ongoing-request=\"false\", expiry-date=\"{date}\"");
    let user = map(&[("x-amz-restore", text(&value))]);
    let held: [Entry<'_>; 4] = [
        ("ID", uuid(VERSION_B)),
        ("DDir", uuid(DIR_A)),
        ("MetaSys", system),
        ("MetaUsr", user),
    ];
    version(1, "V2Obj", map(&held))
}

#[tokio::test]
async fn the_expiry_of_a_restored_copy_is_read_as_the_server_reads_it() {
    let (drive, _dir) = open("lookup-restore").await;
    for date in [
        "Fri, 01 Jan 2100 00:00:00 GMT",
        "Mon, 01 Jan 2100 00:00:00 GMT",
        "Thu, 1 Jan 2100 00:00:00 GMT",
        "Fri,  1 Jan 2100 00:00:00 GMT",
        "Fri, 001 Jan 2100 00:00:00 GMT",
        "fri, 01 Jan 2100 00:00:00 GMT",
        "Friday, 01 Jan 2100 00:00:00 GMT",
        "Sat, 01 Jan 2000 00:00:00 GMT",
        "Fri, 31 Dec 9999 00:00:00 GMT",
    ] {
        agree(&drive, &wrapped(2, &versions_map(&[restored(date)]), &[]), date);
    }
}

fn upstream() -> MetaPrefix {
    let profile = include_str!("../../../../../../tests/fixtures/vendor_compat.txt");
    let vendor = Vendor::new(profile.lines().next().unwrap().trim()).unwrap();
    MetaPrefix::upstream_of(&vendor)
}

/// The key of `name` in the spelling of the vendor and in the one the server looks up, in both orders, and alone.
fn spellings(name: &str, values: [&[u8]; 2]) -> [Vec<(String, Vec<u8>)>; 4] {
    let entry = |prefix: &str, at: usize| (format!("{prefix}{name}"), bin(values[at]));
    let vendor = entry(upstream().lower(), 0);
    let own = entry("x-s3lite-internal-", 1);
    [
        vec![vendor.clone(), own.clone()],
        vec![own.clone(), vendor.clone()],
        vec![vendor],
        vec![own],
    ]
}

fn system(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let entries: Vec<Entry<'_>> = entries
        .iter()
        .map(|(key, value)| (key.as_str(), value.clone()))
        .collect();
    map(&entries)
}

#[tokio::test]
async fn a_drive_writing_the_spelling_of_a_vendor_looks_up_the_servers_own_key_first() {
    let (drive, _dir) = open("lookup-vendor").await;
    let settings = XlMetaSettings {
        meta_prefix: upstream(),
        ..drive.host.xl_meta_settings()
    };
    let header = object_record(&drive, |_| {}).0;
    let judged = |body: Vec<u8>, case: &str| {
        for bodies in [1, 3] {
            let record = (header.clone(), body.clone());
            agree_under(settings, &framed(3, &block(bodies, &[record]), &[]), case);
        }
        agree_under(settings, &wrapped(2, &versions_map(&[body]), &[]), case);
    };
    let times: [&[u8]; 2] = [b"2024-01-02T03:04:05+02:00", b"2024-02-02T03:04:05+03:00"];
    for name in ["replication-timestamp", "replica-timestamp"] {
        for entries in spellings(name, times) {
            let marker = map(&[("MTime", number(1)), ("MetaSys", system(&entries))]);
            let body = version(2, "DelObj", marker);
            judged(body, &format!("{entries:?}"));
        }
    }
    for entries in spellings("transition-status", [b"complete", b"pending"]) {
        let held = [
            ("ID", uuid(VERSION_B)),
            ("DDir", uuid(DIR_A)),
            ("MetaSys", system(&entries)),
        ];
        judged(version(1, "V2Obj", map(&held)), &format!("{entries:?}"));
    }
}
