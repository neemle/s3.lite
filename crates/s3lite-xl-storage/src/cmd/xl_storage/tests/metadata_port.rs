//! The cleaning of an object through the metadata port against the server's own reading of the same record: what
//! survives on the drive, the metadata that stays and the answer have to be the same for every record.
use super::*;
use crate::cmd::xl_storage::metadata_format::metadata_format;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_types::cmd::{ErasureAlgo, XlMetaV2Version};

const DIR_A: &str = "77777777-7777-4777-8777-777777777777";

/// A version record: its header and its body.
pub(super) type Record = (Vec<u8>, Vec<u8>);

pub(super) fn server_meta(drive: &XlStorage) -> XlMetaV2 {
    XlMetaV2::with_settings(drive.host.xl_meta_settings())
}

/// A delete marker over a version with a data directory and one with inline data.
pub(super) fn three_versions(drive: &XlStorage) -> XlMetaV2 {
    let mut xl = server_meta(drive);
    xl.add_version(inline_upload("photos", "obj", VERSION_A, b"hello"))
        .unwrap();
    xl.add_version(staged_upload("photos", "obj", VERSION_B, DIR_A))
        .unwrap();
    let mut marker = new_file_info("obj", 2, 2);
    marker.deleted = true;
    marker.version_id = "88888888-8888-4888-8888-888888888888".to_string();
    marker.mod_time = s3lite_time::Timestamp::from_secs_nanos(1_800_000_000, 0);
    xl.add_version(marker).unwrap();
    xl
}

pub(super) fn records(xl: &XlMetaV2) -> Vec<Record> {
    xl.versions
        .iter()
        .map(|version| (version.header.encode_msg(Vec::new()), version.meta.clone()))
        .collect()
}

/// A bin object in its shortest form, as the server writes it.
fn bin(out: &mut Vec<u8>, data: &[u8]) {
    match u8::try_from(data.len()) {
        Ok(length) => out.extend_from_slice(&[0xc4, length]),
        Err(_) => {
            out.push(0xc5);
            out.extend_from_slice(&(data.len() as u16).to_be_bytes());
        }
    }
    out.extend_from_slice(data);
}

/// The container around a metadata block, with the checksum of the block as it is.
pub(super) fn framed(minor: u8, block: &[u8], section: &[u8]) -> Vec<u8> {
    let mut out = vec![b'X', b'L', b'2', b' ', 1, 0, minor, 0];
    out.push(0xc6);
    out.extend_from_slice(&(block.len() as u32).to_be_bytes());
    out.extend_from_slice(block);
    out.push(0xce);
    out.extend_from_slice(&(xxhash_rust::xxh64::xxh64(block, 0) as u32).to_be_bytes());
    out.extend_from_slice(section);
    out
}

pub(super) fn block(meta_version: u8, records: &[Record]) -> Vec<u8> {
    let mut out = vec![3, meta_version, records.len() as u8];
    for (header, body) in records {
        bin(&mut out, header);
        bin(&mut out, body);
    }
    out
}

/// The inline section of the given names, each with a shard of one byte.
fn section(names: &[&[u8]]) -> Vec<u8> {
    let mut out = vec![1, 0x80 + names.len() as u8];
    for name in names {
        out.push(0xa0 + name.len() as u8);
        out.extend_from_slice(name);
        out.extend_from_slice(&[0xc4, 1, 9]);
    }
    out
}

fn stale_section() -> Vec<u8> {
    section(&[b"gone", b"leftover"])
}

#[derive(Debug, PartialEq)]
struct Outcome {
    answer: Result<(), String>,
    kept: Vec<String>,
    meta: Vec<u8>,
}

fn prepare(dir: &UnitDir, object: &str, record: &[u8]) {
    let _ = std::fs::remove_dir_all(dir.child(&format!("photos/{object}")));
    for data_dir in [DIR_A, STRAY_DIR, VERSION_A] {
        std::fs::create_dir_all(dir.child(&format!("photos/{object}/{data_dir}"))).unwrap();
    }
    std::fs::write(dir.child(&format!("photos/{object}/xl.meta")), record).unwrap();
}

fn outcome(dir: &UnitDir, object: &str, answer: crate::prelude::Result<()>) -> Outcome {
    let entries = std::fs::read_dir(dir.child(&format!("photos/{object}"))).unwrap();
    let mut kept: Vec<_> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    kept.sort();
    Outcome {
        answer: answer.map_err(|error| format!("{error}")),
        kept,
        meta: std::fs::read(dir.child(&format!("photos/{object}/xl.meta"))).unwrap(),
    }
}

/// The names of the data the versions hold, read with the server's own decoder.
fn server_names(xl: &XlMetaV2) -> crate::prelude::Result<Vec<String>> {
    let text = |id: [u8; 16]| uuid::Uuid::from_bytes(id).to_string();
    let mut names = Vec::new();
    for found in xl.versions.iter().filter(|found| found.header.type_.0 != 2) {
        let mut version = XlMetaV2Version::default();
        version.unmarshal_v(3, &found.meta)?;
        if found.header.type_.0 == 1 {
            let object = version
                .object_v2
                .ok_or_else(|| anyhow::anyhow!("obj.ObjectV2 unexpectedly nil"))?;
            let id = object.version_id;
            names.push(text(object.data_dir));
            names.push(if id == [0; 16] { "null".to_string() } else { text(id) });
        } else if found.header.type_.0 == 3 {
            let object = version
                .object_v1
                .ok_or_else(|| anyhow::anyhow!("obj.ObjectV1 unexpectedly nil"))?;
            names.push(object.data_dir.clone());
        }
    }
    Ok(names)
}

/// Cleaning as the server's own types do it: its loader, its names, its removal and its writer.
fn server_cleaning(drive: &XlStorage, dir: &UnitDir, record: &[u8]) -> crate::prelude::Result<()> {
    if !s3lite_types::cmd::is_xl2_v1_format(record) {
        return Ok(());
    }
    let mut xl = server_meta(drive);
    xl.load_or_convert(record)?;
    let names = server_names(&xl)?;
    for entry in std::fs::read_dir(dir.child("photos/old")).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        if entry.path().is_dir() && uuid::Uuid::parse_str(&name).is_ok() && !names.contains(&name) {
            std::fs::remove_dir_all(entry.path()).unwrap();
        }
    }
    let (keys, listed) = xl.data.list();
    listed?;
    let mut stale: std::collections::HashSet<String> = keys.into_iter().collect();
    for name in &names {
        stale.remove(name);
    }
    let stale: Vec<&str> = stale.iter().map(String::as_str).collect();
    if !stale.is_empty() && xl.data.remove(&stale) {
        std::fs::write(dir.child("photos/old/xl.meta"), xl.append_to(Vec::new())?).unwrap();
    }
    Ok(())
}

pub(super) async fn agree(drive: &XlStorage, dir: &UnitDir, record: &[u8], case: &str) -> Outcome {
    let ctx = Ctx::background();
    prepare(dir, "obj", record);
    prepare(dir, "old", record);
    let answer = drive.clean_abandoned_data(&ctx, "photos", "obj").await;
    let found = outcome(dir, "obj", answer);
    let answer = server_cleaning(drive, dir, record);
    assert_eq!(found, outcome(dir, "old", answer), "{case}");
    found
}

pub(super) async fn open(tag: &str) -> (std::sync::Arc<XlStorage>, UnitDir) {
    let (drive, dir) = open_drive(tag, FORMAT);
    drive.make_vol(&Ctx::background(), "photos").await.unwrap();
    (drive, dir)
}

/// What the server writes for the three versions and a stale entry, with the metadata block and the inline section.
pub(super) fn base(drive: &XlStorage) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut xl = three_versions(drive);
    xl.data.replace(STALE_INLINE_DIR, b"leftover");
    let written = xl.append_to(vec![]).unwrap();
    let length = u32::from_be_bytes(written[9..13].try_into().unwrap()) as usize;
    let (block, rest) = written[13..].split_at(length);
    let (block, section) = (block.to_vec(), rest[5..].to_vec());
    (written, block, section)
}

#[tokio::test]
async fn a_record_of_the_server_is_cleaned_through_the_port_as_before() {
    let (drive, dir) = open("clean-port-written").await;
    let (written, _, _) = base(&drive);
    let format = metadata_format(drive.host.xl_meta_settings());
    assert!(
        format.read_stored(&written).is_ok(),
        "the codec takes what the server writes"
    );

    let found = agree(&drive, &dir, &written, "as written").await;

    assert_eq!(found.answer, Ok(()));
    assert!(found.meta.len() < written.len(), "the stale entry went");
    assert!(found.kept.contains(&DIR_A.to_string()) && !found.kept.contains(&STRAY_DIR.to_string()));
}

#[tokio::test]
async fn every_changed_byte_under_a_right_checksum_is_judged_as_before() {
    let (drive, dir) = open("clean-port-changed").await;
    let (written, block, inline) = base(&drive);
    assert_eq!(framed(3, &block, &inline), written);
    for at in 0..block.len() {
        for mask in [0x01, 0x80] {
            let mut changed = block.clone();
            changed[at] ^= mask;
            let record = framed(3, &changed, &inline);
            agree(&drive, &dir, &record, &format!("block byte {at} mask {mask}")).await;
        }
    }
    for at in written.len() - inline.len()..written.len() {
        let mut changed = written.clone();
        changed[at] ^= 0x01;
        agree(&drive, &dir, &changed, &format!("inline byte {at}")).await;
    }
}

/// The record of one object version after `change`.
fn object_record(drive: &XlStorage, change: impl FnOnce(&mut XlMetaV2Version)) -> Record {
    let mut xl = server_meta(drive);
    xl.add_version(staged_upload("photos", "obj", VERSION_B, DIR_A))
        .unwrap();
    let (_, mut version) = xl.stored_versions().unwrap().remove(0);
    change(&mut version);
    (
        xl.versions[0].header.encode_msg(Vec::new()),
        version.encode_msg(Vec::new()),
    )
}

fn unknown_algorithm(version: &mut XlMetaV2Version) {
    version.object_v2.as_mut().unwrap().erasure_algorithm = ErasureAlgo(9);
}

#[tokio::test]
async fn an_unknown_algorithm_does_not_hide_a_field_that_cannot_be_read() {
    let (drive, dir) = open("clean-port-algorithm").await;
    let (header, mut body) = object_record(&drive, unknown_algorithm);
    let alone = framed(3, &block(3, &[(header.clone(), body.clone())]), &stale_section());
    assert_eq!(agree(&drive, &dir, &alone, "unknown algorithm").await.answer, Ok(()));
    for minor in [1, 2] {
        let mut legacy = vec![0x81, 0xa8];
        legacy.extend_from_slice(b"Versions");
        legacy.push(0x91);
        legacy.extend_from_slice(&body);
        let record = framed(minor, &legacy, &stale_section());
        agree(&drive, &dir, &record, "unknown algorithm in an older container").await;
    }

    let size = body.windows(5).position(|window| window == b"\xa4Size").unwrap();
    body[size + 5] = 0xc3;
    let record = framed(3, &block(3, &[(header, body)]), &stale_section());
    let found = agree(&drive, &dir, &record, "a size that is no number").await;

    assert!(found.answer.is_err());
    assert!(found.kept.contains(&STRAY_DIR.to_string()), "nothing is deleted");
}

#[tokio::test]
async fn a_delete_marker_of_an_older_version_without_its_object_stops_the_cleaning() {
    let (drive, dir) = open("clean-port-marker").await;
    let xl = three_versions(&drive);
    let header = records(&xl).remove(0).0;
    let body = vec![0x82, 0xa4, b'T', b'y', b'p', b'e', 2, 0xa1, b'v', 0];
    let record = framed(3, &block(1, &[(header, body)]), &stale_section());

    let found = agree(&drive, &dir, &record, "marker without its object").await;

    assert!(found.answer.is_err());
    assert!(found.kept.contains(&STRAY_DIR.to_string()), "nothing is deleted");
}

#[tokio::test]
async fn an_older_record_is_repaired_and_written_as_before() {
    let (drive, dir) = open("clean-port-repair").await;
    let repaired = object_record(&drive, |version| {
        version.written_by_version = 1_710_000_000;
        let object = version.object_v2.as_mut().unwrap();
        object.part_indices.push(vec![1]);
        let key = "x-s3lite-Internal-compression".to_string();
        object.meta_sys.insert(key, b"klauspost/compress/s2".to_vec());
        object.meta_user = Default::default();
    });
    let record = framed(3, &block(2, &[repaired]), &stale_section());

    assert_eq!(
        agree(&drive, &dir, &record, "compression index repair").await.answer,
        Ok(())
    );
}

#[tokio::test]
async fn a_header_of_an_unknown_type_and_many_stale_names_are_judged_as_before() {
    let (drive, dir) = open("clean-port-names").await;
    let (header, body) = object_record(&drive, |_| {});
    let mut unknown = header.clone();
    let kind = unknown.len() - 4;
    unknown[kind] = 9;
    let record = framed(3, &block(3, &[(unknown, body.clone())]), &stale_section());
    agree(&drive, &dir, &record, "unknown header type").await;

    let names: [&[u8]; 7] = [b"a", b"b", b"c", b"d", b"e", b"f", b"\xff"];
    let versions = [(header, body)];
    let format = metadata_format(drive.host.xl_meta_settings());
    assert!(
        format
            .read_stored(&framed(3, &block(3, &versions), &section(&names[..6])))
            .is_ok()
    );
    for stale in [&names[..6], &names[..]] {
        let record = framed(3, &block(3, &versions), &section(stale));
        assert_eq!(agree(&drive, &dir, &record, "many stale names").await.answer, Ok(()));
    }
}
