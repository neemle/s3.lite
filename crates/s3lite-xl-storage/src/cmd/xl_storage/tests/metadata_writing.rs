//! A version is added to the xl.meta of an object as the server's writer does it, and an xl.meta is replaced by a new one
//! only when the loader of the server refuses it as well: the versions and the inline data in a record that the codec
//! cannot read are never written over.
use super::metadata_port::open;
use super::*;
use s3lite_types::cmd::XlMetaV2;
use xxhash_rust::xxh64::xxh64;

/// The record of two versions the drive writes.
fn stored(drive: &XlStorage) -> Vec<u8> {
    let first = drive.add_version_to_meta_buf(Vec::new(), inline_upload("photos", "obj", VERSION_A, b"hello")).unwrap();
    drive.add_version_to_meta_buf(first, staged_upload("photos", "obj", VERSION_B, DATA_A)).unwrap()
}

/// The record with its versions changed by `change` and its checksum right.
fn rebuilt(record: &[u8], change: impl FnOnce(&mut Vec<(Vec<u8>, Vec<u8>)>)) -> Vec<u8> {
    let length = u32::from_be_bytes(record[9..13].try_into().unwrap()) as usize;
    let block = &record[13..13 + length];
    let (count, mut rest) = s3lite_msgp::read_int64_bytes(&block[2..]).unwrap();
    let mut entries = Vec::new();
    for _ in 0..count {
        let (header, after_header) = s3lite_msgp::read_bytes_zc(rest).unwrap();
        let (body, after) = s3lite_msgp::read_bytes_zc(after_header).unwrap();
        entries.push((header.to_vec(), body.to_vec()));
        rest = after;
    }
    change(&mut entries);
    let mut block = vec![3, 3, entries.len() as u8];
    for (header, body) in &entries {
        block = s3lite_msgp::append_bytes(s3lite_msgp::append_bytes(block, header), body);
    }
    let mut out = record[..9].to_vec();
    out.extend_from_slice(&(block.len() as u32).to_be_bytes());
    out.extend_from_slice(&block);
    out.push(0xce);
    out.extend_from_slice(&(xxh64(&block, 0) as u32).to_be_bytes());
    out.extend_from_slice(&record[18 + length..]);
    out
}

/// What the server makes of adding the version to the record.
fn server_added(drive: &XlStorage, record: &[u8], info: FileInfo) -> Vec<u8> {
    let mut xl = XlMetaV2::with_settings(drive.host.xl_meta_settings());
    if !record.is_empty() {
        xl.load(record).unwrap();
    }
    xl.add_version(info).unwrap();
    xl.append_to(Vec::new()).unwrap()
}

#[tokio::test]
async fn a_record_the_server_takes_is_added_to_as_the_server_does() {
    let (drive, _dir) = open("add-flags").await;
    let record = stored(&drive);
    assert_eq!(record, server_added(&drive, &server_added(&drive, &[], inline_upload("photos", "obj", VERSION_A, b"hello")), staged_upload("photos", "obj", VERSION_B, DATA_A)));
    let flagged = rebuilt(&record, |entries| {
        for (header, _) in entries.iter_mut() {
            let at = header.len() - 3;
            header[at] |= 0x48;
        }
    });
    let added = || inline_upload("photos", "obj", "44444444-4444-4444-8444-444444444444", b"more");
    let written = drive.add_version_to_meta_buf(flagged.clone(), added()).unwrap();
    assert_eq!(written, server_added(&drive, &flagged, added()));
}

#[tokio::test]
async fn a_record_only_the_server_takes_is_refused_and_not_started_again() {
    let (drive, _dir) = open("add-unknown-kind").await;
    let kinded = rebuilt(&stored(&drive), |entries| {
        let at = entries[0].0.len() - 4;
        entries[0].0[at] = 9;
    });
    assert!(XlMetaV2::with_settings(drive.host.xl_meta_settings()).load(&kinded).is_ok(), "the server takes it");
    let refused = drive.add_version_to_meta_buf(kinded, inline_upload("photos", "obj", VERSION_B, b"x"));
    assert!(refused.is_err(), "the versions in it are not dropped");
}

#[tokio::test]
async fn a_record_nobody_loads_starts_a_new_one_as_it_did() {
    let (drive, _dir) = open("add-damaged").await;
    let mut damaged = stored(&drive);
    let length = u32::from_be_bytes(damaged[9..13].try_into().unwrap()) as usize;
    damaged[17 + length] ^= 0xff;
    assert!(XlMetaV2::with_settings(drive.host.xl_meta_settings()).load(&damaged).is_err());
    let info = || inline_upload("photos", "obj", VERSION_B, b"x");
    let written = drive.add_version_to_meta_buf(damaged, info()).unwrap();
    assert_eq!(written, server_added(&drive, &[], info()));
    for other in [Vec::new(), b"{\"format\":\"xl\"}".to_vec()] {
        assert_eq!(drive.add_version_to_meta_buf(other, info()).unwrap(), server_added(&drive, &[], info()));
    }
}

#[tokio::test]
async fn a_version_that_cannot_be_written_leaves_a_good_record_to_the_caller() {
    let (drive, _dir) = open("add-refused").await;
    let record = stored(&drive);
    let mut negative = inline_upload("photos", "obj", VERSION_B, b"x");
    negative.parts[0].size = -1;
    assert!(drive.add_version_to_meta_buf(record, negative).is_err());
}
