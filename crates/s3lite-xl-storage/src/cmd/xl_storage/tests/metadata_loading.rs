//! What a loaded record holds, the codec of the metadata port against the server's own loader: the versions with their
//! headers and bodies, the section of inline data and the error, for older containers, older bodies the server writes
//! again while loading them, and every changed byte of each.
use super::metadata_port::{block, framed, open, three_versions};
use super::*;
use crate::cmd::xl_storage::metadata_format::metadata_format;
use s3lite_msgp as msgp;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{MetadataError, StoredRecord};
use s3lite_types::cmd::{
    FileInfo, FileInfoOpts, FileInfoRequest, XlMetaSettings, XlMetaV2, XlMetaV2Version, get_file_info,
};

/// A header as both sides hold it.
type Header = ([u8; 16], i64, [u8; 4], u8, u8, u8, u8);
type Loaded = Result<(Vec<(Header, Vec<u8>)>, Vec<u8>), String>;

fn of_server(mut xl: XlMetaV2, record: &[u8]) -> Loaded {
    xl.load(record).map_err(|error| error.to_string())?;
    let versions = xl.versions.iter().map(|version| {
        let h = &version.header;
        let header = (
            h.version_id,
            h.mod_time,
            h.signature,
            h.type_.0,
            h.flags.0,
            h.ec_n,
            h.ec_m,
        );
        (header, version.meta.clone())
    });
    Ok((versions.collect(), xl.data.0.clone()))
}

fn of_codec(read: Result<StoredRecord, MetadataError>) -> Loaded {
    let record = read.map_err(|error| match error {
        MetadataError::Damaged => StorageError::FileCorrupt.to_string(),
        refused => refused.to_string(),
    })?;
    let versions = record.versions.into_iter().map(|version| {
        let h = version.header;
        let header = (h.id, h.modified_ns, h.signature, h.kind, h.flags, h.parity, h.data);
        (header, version.body)
    });
    Ok((versions.collect(), record.inline))
}

pub(super) fn agree(drive: &XlStorage, record: &[u8], case: &str) {
    agree_under(drive.host.xl_meta_settings(), record, case);
}

/// Both loaders of a drive with the given settings hold the same record.
pub(super) fn agree_under(settings: XlMetaSettings, record: &[u8], case: &str) {
    let format = metadata_format(settings);
    let server = of_server(XlMetaV2::with_settings(settings), record);
    assert_eq!(of_codec(format.read_stored(record)), server, "{case}");
    reads_agree(settings, record, case);
}

/// The answer to a read as both sides show it, or the words of the error.
fn shown(answer: anyhow::Result<FileInfo>) -> Result<String, String> {
    let value = answer.map(|info| serde_json::to_value(info).unwrap().to_string());
    value.map_err(|error| error.to_string())
}

/// The reads of a drive with the given settings are answered as the server's reader answered them.
pub(super) fn reads_agree(settings: XlMetaSettings, record: &[u8], case: &str) {
    let format = metadata_format(settings);
    for version_id in ["", "null", VERSION_A, VERSION_B] {
        for free in [false, true] {
            let request = FileInfoRequest {
                volume: "photos",
                path: "obj",
                version_id,
                incl_free_vers: free,
                all_parts: true,
            };
            let options = FileInfoOpts {
                incl_free_versions: free,
                data: true,
            };
            let server = get_file_info(record, "photos", "obj", version_id, options);
            let found = format.file_info(record, &request, true);
            assert_eq!(shown(found), shown(server), "{case}: id {version_id:?}, free {free}");
        }
    }
}

/// Every byte of `payload` changed in turn, and every cut of it.
fn damaged(payload: &[u8]) -> impl Iterator<Item = (String, Vec<u8>)> + '_ {
    let replaced = (0..payload.len()).flat_map(move |at| {
        [0x00, 0x01, 0x03, 0x80, 0x90, 0xa1, 0xc0, 0xc4, 0xff].map(|byte| {
            let mut out = payload.to_vec();
            out[at] = byte;
            (format!("byte {at} set to {byte:#x}"), out)
        })
    });
    let cut = (0..payload.len()).map(|length| (format!("cut to {length}"), payload[..length].to_vec()));
    replaced.chain(cut)
}

fn text(out: Vec<u8>, value: &str) -> Vec<u8> {
    msgp::append_string(out, value)
}

/// A container of the second form on: the map of versions in a bin, its checksum and the inline section.
pub(super) fn wrapped(minor: u8, payload: &[u8], section: &[u8]) -> Vec<u8> {
    let mut out = vec![b'X', b'L', b'2', b' ', 1, 0, minor, 0];
    out = msgp::append_bytes(out, payload);
    if minor >= 2 {
        out = msgp::append_uint32(out, xxhash_rust::xxh64::xxh64(payload, 0) as u32);
    }
    out.extend_from_slice(section);
    out
}

/// The map a container before the index holds, with a member the server skips.
pub(super) fn versions_map(bodies: &[Vec<u8>]) -> Vec<u8> {
    let out = text(msgp::append_map_header(Vec::new(), 2), "Other");
    let out = text(msgp::append_int(out, 7), "Versions");
    let out = msgp::append_array_header(out, bodies.len() as u32);
    bodies.iter().fold(out, |mut out, body| {
        out.extend_from_slice(body);
        out
    })
}

fn server_bodies(drive: &XlStorage) -> Vec<Vec<u8>> {
    let xl = three_versions(drive);
    xl.versions.iter().map(|version| version.meta.clone()).collect()
}

/// A version of the first form with every member.
fn first_form() -> Vec<u8> {
    let release = s3lite_types::cmd::XL_V1_SECTION_MSGP.get();
    let out = text(msgp::append_map_header(Vec::new(), 2), "Type");
    let out = text(msgp::append_uint8(out, 3), "V1Obj");
    let out = text(msgp::append_map_header(out, 8), "Version");
    let out = text(text(out, "1.0.1"), "Format");
    let out = text(text(out, "xl"), "Stat");
    let out = text(msgp::append_map_header(out, 2), "Size");
    let out = text(msgp::append_int64(out, 9), "ModTime");
    let out = msgp::append_wire_time(out, s3lite_time::Timestamp::from_secs_nanos(1_600_000_000, 5));
    let out = text(out, "Erasure");
    let out = text(msgp::append_map_header(out, 3), "Algorithm");
    let out = text(text(out, "klauspost/reedsolomon/vandermonde"), "Index");
    let out = text(msgp::append_int(out, 2), "Checksums");
    let out = msgp::append_map_header(msgp::append_array_header(out, 1), 0);
    let out = text(msgp::append_map_header(text(out, release), 1), "Release");
    let out = text(text(out, "old"), "Meta");
    let out = text(msgp::append_map_header(out, 1), "content-type");
    let out = text(text(out, "text/plain"), "Parts");
    let out = msgp::append_array_header(out, 2);
    let out = msgp::append_map_header(out, 0);
    let out = text(msgp::append_map_header(out, 3), "i");
    let out = text(msgp::append_bytes(out, b"index"), "crc");
    let out = text(msgp::append_map_header(out, 1), "CRC32");
    let out = text(text(out, "value"), "err");
    let out = text(text(out, "failed"), "DataDir");
    text(out, "legacy")
}

/// A version whose records name one member each, read over the version before it.
fn partial() -> Vec<u8> {
    let out = text(msgp::append_map_header(Vec::new(), 2), "V2Obj");
    let out = text(msgp::append_map_header(out, 1), "Size");
    let out = text(msgp::append_int64(out, 3), "v");
    msgp::append_uint64(out, 1)
}

#[tokio::test]
async fn the_containers_before_the_index_load_as_before() {
    let (drive, _dir) = open("loading-older").await;
    let mut bodies = server_bodies(&drive);
    bodies.push(first_form());
    bodies.push(partial());
    let unknown = msgp::append_uint8(text(msgp::append_map_header(Vec::new(), 1), "Type"), 9);
    bodies.push(unknown);
    let payload = versions_map(&bodies);
    let first = [&b"XL2 1   "[..], &payload].concat();
    agree(&drive, &first, "the first container");
    for minor in [0, 1, 2, 3, 4] {
        let mut record = wrapped(minor, &payload, &[1, 0x80]);
        agree(&drive, &record, &format!("minor {minor}"));
        record[4] = 2;
        agree(&drive, &record, &format!("major 2 minor {minor}"));
        record[4] = 0;
        agree(&drive, &record, &format!("major 0 minor {minor}"));
    }
    agree(&drive, b"XL2 \x01\x00\x01\x00", "no data");
}

#[tokio::test]
async fn every_damaged_older_container_is_judged_as_before() {
    let (drive, _dir) = open("loading-older-damaged").await;
    let mut bodies = server_bodies(&drive);
    bodies.push(first_form());
    let payload = versions_map(&bodies[2..]);
    for (case, changed) in damaged(&payload) {
        agree(&drive, &wrapped(2, &changed, &[]), &case);
    }
    let sound = wrapped(2, &versions_map(&bodies[..1]), &[1, 0x81, 0xa1, b'k', 0xc4, 1, 9]);
    for (case, changed) in damaged(&sound) {
        if changed.starts_with(b"XL2 ") {
            agree(&drive, &changed, &case);
        }
    }
}

/// The bodies an indexed record of an older form holds, each of them written again by the server while it loads.
fn rewritten(drive: &XlStorage) -> Vec<XlMetaV2Version> {
    let decoded = |body: &[u8]| {
        let mut version = XlMetaV2Version::default();
        version.unmarshal_v(3, body).unwrap();
        version
    };
    let bodies = server_bodies(drive);
    let mut marker = decoded(&bodies[0]);
    let system = &mut marker.delete_marker.as_mut().unwrap().meta_sys;
    for name in ["replication-timestamp", "replica-timestamp"] {
        let key = format!("x-s3lite-internal-{name}");
        system.insert(key, b"2024-01-02T03:04:05.500+02:00".to_vec());
    }
    system.insert("x-s3lite-internal-free-version".to_string(), Vec::new());
    let mut object = decoded(&bodies[1]);
    object.written_by_version = 1_710_000_000;
    let held = object.object_v2.as_mut().unwrap();
    let key = "X-S3lite-Internal-compression".to_string();
    held.meta_sys.insert(key, b"klauspost/compress/s2".to_vec());
    held.meta_user
        .insert("x-amz-restore".to_string(), "ongoing-request=\"false\"".to_string());
    for (number, size) in [(1, 100), (2, 10 << 20)] {
        held.part_numbers.push(number);
        held.part_sizes.push(size);
        held.part_actual_sizes.push(size);
        held.part_indices.push(b"PartIdx".to_vec());
    }
    let mut small = object.clone();
    small.object_v2.as_mut().unwrap().part_actual_sizes = msgp::Nilable::new(vec![1, 2, 3]);
    vec![marker, object, small]
}

fn headed(versions: &[XlMetaV2Version]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let records = versions.iter().map(|version| {
        let header = version.header().encode_msg(Vec::new());
        (header, version.encode_msg(Vec::new()))
    });
    records.collect()
}

#[tokio::test]
async fn the_versions_written_again_while_loading_come_out_the_same() {
    let (drive, _dir) = open("loading-rewritten").await;
    let records = headed(&rewritten(&drive));
    for bodies in 0..=3 {
        for record in &records {
            let framed = framed(3, &block(bodies, std::slice::from_ref(record)), &[]);
            agree(&drive, &framed, &format!("form {bodies}"));
        }
    }
    for (header, body) in &records {
        for (case, changed) in damaged(body) {
            let record = (header.clone(), changed);
            agree(&drive, &framed(3, &block(1, &[record]), &[]), &case);
        }
    }
}
