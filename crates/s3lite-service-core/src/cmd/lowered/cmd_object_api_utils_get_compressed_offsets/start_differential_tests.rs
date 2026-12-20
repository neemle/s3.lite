//! The start of a ranged read of a compressed object, worked out by the transformation, against the translated code
//! on the same objects; and the cases the two answer differently.

use super::compressed_start::CompressedStart;
use super::legacy_start;
use crate::cmd::AppState;
use s3lite_crypto::internal::crypto;
use s3lite_types::cmd::{ObjectInfo, ObjectPartInfo};
use s3lite_types::reloc::{misc::COMPRESSION_ALGORITHM_V2, reserved::RESERVED_METADATA_PREFIX};
use std::collections::HashMap;
use tokio::io::AsyncReadExt;

type Fields = (usize, i64, i64, i64, u32);

fn fields(start: &CompressedStart) -> Fields {
    (start.first_part_index, start.compressed_offset, start.part_skip, start.decrypt_skip, start.sequence_number)
}

/// The size of a stored S2 stream of `length` bytes of mixed content and the index of its blocks, as a part record keeps it.
async fn indexed(length: usize) -> (u64, Vec<u8>) {
    let data: Vec<u8> = (0..length)
        .map(|at| ((((at * 2_654_435_761) >> 11) as u8) & 0x3f) ^ b"cat dog bird "[at % 13])
        .collect();
    let (sink, mut source) = tokio::io::duplex(64 << 10);
    let (index, stored) = tokio::join!(
        async {
            let mut writer = s3lite_s2::new_writer(sink, vec![s3lite_s2::writer_block_size(64 << 10)]);
            assert_eq!(writer.write_from(&data[..]).await.unwrap(), data.len());
            let (index, closed) = writer.close_index().await;
            closed.unwrap();
            s3lite_s2::remove_index_headers(&index[..])
        },
        async {
            let mut stored = Vec::new();
            source.read_to_end(&mut stored).await.unwrap();
            stored.len() as u64
        },
    );
    assert!(!index.is_empty());
    (stored, index)
}

const NONE: &[u8] = &[];

/// A part as (stored size, client size, index).
type Part<'index> = (u64, u64, &'index [u8]);

fn object(parts: &[Part<'_>], encrypted: bool) -> ObjectInfo {
    let mut user_defined = HashMap::new();
    if encrypted {
        user_defined.insert(crypto::META_SEALED_KEY_SSEC.to_string(), "sealed".to_string());
    }
    ObjectInfo {
        size: parts.iter().map(|part| part.0 as i64).sum(),
        actual_size: Some(parts.iter().map(|part| part.1 as i64).sum()),
        parts: parts
            .iter()
            .enumerate()
            .map(|(at, part)| ObjectPartInfo {
                number: at + 1,
                size: part.0 as i64,
                actual_size: part.1 as i64,
                index: part.2.to_vec(),
                ..Default::default()
            })
            .collect(),
        user_defined,
        ..Default::default()
    }
}

/// Both starts of every offset are the same.
async fn agree(object: &ObjectInfo, step: usize, what: &str) {
    let app = AppState::new();
    let total = object.get_actual_size().unwrap();
    let offsets = (0..total).step_by(step).chain([total - 1]);
    for offset in offsets {
        let old = legacy_start::locate(object, offset);
        let new = CompressedStart::locate(app.host_ports(), object, offset, None).await.unwrap();
        assert_eq!(fields(&old), fields(&new), "{what} at {offset}");
    }
}

#[tokio::test]
async fn parts_without_an_index_start_where_the_translated_code_starts() {
    let plain = object(&[(100, 400, NONE), (0, 0, NONE), (50, 200, NONE), (70, 300, NONE)], false);
    agree(&plain, 1, "plain parts").await;
    let sealed = object(&[(100, 400, NONE), (50, 200, NONE)], true);
    agree(&sealed, 1, "sealed parts").await;
}

#[tokio::test]
async fn an_index_gives_the_start_the_translated_code_gives() {
    let (stored, index) = indexed(600_000).await;
    let one = object(&[(stored, 600_000, &index[..])], false);
    agree(&one, 997, "one indexed part").await;
    let two = object(&[(100, 400, NONE), (stored, 600_000, &index[..])], false);
    agree(&two, 1_009, "an indexed part after a plain one").await;
    let both = object(&[(stored, 600_000, &index[..]), (stored, 600_000, &index[..])], false);
    agree(&both, 10_007, "two indexed parts").await;
}

#[tokio::test]
async fn an_index_of_an_encrypted_object_gives_the_package_the_translated_code_gives() {
    let (stored, index) = indexed(600_000).await;
    let sealed = s3lite_sio::encrypted_size(stored).unwrap();
    let one = object(&[(sealed, 600_000, &index[..])], true);
    agree(&one, 997, "one encrypted part").await;
    let two = object(&[(sealed, 600_000, &index[..]), (sealed, 600_000, &index[..])], true);
    agree(&two, 10_007, "two encrypted parts").await;
}

#[tokio::test]
async fn an_index_that_cannot_be_read_gives_the_start_the_translated_code_gives() {
    let (stored, index) = indexed(600_000).await;
    for encrypted in [false, true] {
        let stored = if encrypted { s3lite_sio::encrypted_size(stored).unwrap() } else { stored };
        let garbage = object(&[(stored, 600_000, &b"not an index"[..])], encrypted);
        agree(&garbage, 10_007, "garbage").await;
        let truncated = object(&[(stored, 600_000, &index[..5])], encrypted);
        agree(&truncated, 10_007, "truncated").await;
    }
}

#[tokio::test]
async fn an_object_without_part_records_is_one_stream() {
    let mut whole = object(&[], false);
    whole.size = 1_000;
    whole.actual_size = Some(5_000);
    agree(&whole, 211, "no part records").await;
}

#[tokio::test]
async fn an_object_without_part_records_and_without_a_client_size_is_damaged() {
    let app = AppState::new();
    let mut whole = object(&[], false);
    whole.size = 1_000;
    whole.actual_size = None;
    whole.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}compression"), COMPRESSION_ALGORITHM_V2.into());
    assert!(CompressedStart::locate(app.host_ports(), &whole, 10, None).await.is_err());
}

#[tokio::test]
async fn an_offset_outside_the_object_is_refused_where_the_translated_code_gave_a_start_past_the_parts() {
    let app = AppState::new();
    let parts = object(&[(100, 400, NONE), (50, 200, NONE)], false);
    let old = legacy_start::locate(&parts, 600);
    assert_eq!(fields(&old), (0, 150, 600, 0, 0));
    let error = CompressedStart::locate(app.host_ports(), &parts, 600, None).await.err().unwrap();
    assert!(format!("{error:#}").contains("range outside the object"), "{error:#}");
}

#[tokio::test]
async fn a_negative_offset_or_size_is_refused() {
    let app = AppState::new();
    let parts = object(&[(100, 400, NONE), (50, 200, NONE)], false);
    let error = CompressedStart::locate(app.host_ports(), &parts, -1, None).await.err().unwrap();
    assert!(format!("{error:#}").contains("negative offset (-1)"), "{error:#}");
    let mut damaged = parts.clone();
    damaged.parts[1].size = -50;
    let error = CompressedStart::locate(app.host_ports(), &damaged, 450, None).await.err().unwrap();
    assert!(format!("{error:#}").contains("negative size (-50)"), "{error:#}");
}

/// What the multipart writer leaves behind: the client size of the last part is not known and stays -1.
fn upload_with_an_unknown_last_part() -> ObjectInfo {
    let part = |number: usize, size: i64, actual_size: i64| ObjectPartInfo { number, size, actual_size, ..Default::default() };
    ObjectInfo { size: 220, parts: vec![part(1, 100, 400), part(2, 50, 200), part(3, 70, -1)], ..Default::default() }
}

#[tokio::test]
async fn a_range_in_an_earlier_part_does_not_need_the_size_of_a_later_one() {
    let app = AppState::new();
    let object = upload_with_an_unknown_last_part();
    // bytes=0-0, the end of the first part, the start and the end of the middle one
    for offset in [0, 399, 400, 599] {
        let old = legacy_start::locate(&object, offset);
        let new = CompressedStart::locate(app.host_ports(), &object, offset, None).await.unwrap();
        assert_eq!(fields(&old), fields(&new), "at {offset}");
    }
    let start = CompressedStart::locate(app.host_ports(), &object, 450, None).await.unwrap();
    assert_eq!((start.first_part_index, start.compressed_offset, start.part_skip), (1, 100, 50));
}

#[tokio::test]
async fn a_range_in_the_part_of_an_unknown_size_is_refused() {
    let app = AppState::new();
    let error = CompressedStart::locate(app.host_ports(), &upload_with_an_unknown_last_part(), 600, None).await.err().unwrap();
    assert!(format!("{error:#}").contains("negative size (-1)"), "{error:#}");
}

#[tokio::test]
async fn sizes_that_do_not_fit_or_are_negative_without_part_records_are_refused() {
    let app = AppState::new();
    let part = |size: i64, actual_size: i64| ObjectPartInfo { size, actual_size, ..Default::default() };
    let huge = ObjectInfo { parts: vec![part(i64::MAX, 1), part(1, 1)], ..Default::default() };
    let error = CompressedStart::locate(app.host_ports(), &huge, 5, None).await.err().unwrap();
    assert!(format!("{error:#}").contains("do not fit"), "{error:#}");
    let unknown = ObjectInfo { size: 5, actual_size: Some(-1), ..Default::default() };
    let error = CompressedStart::locate(app.host_ports(), &unknown, 0, None).await.err().unwrap();
    assert!(format!("{error:#}").contains("negative size (-1)"), "{error:#}");
    let negative = ObjectInfo { size: -5, ..Default::default() };
    let error = CompressedStart::locate(app.host_ports(), &negative, 0, None).await.err().unwrap();
    assert!(format!("{error:#}").contains("negative size (-5)"), "{error:#}");
}

#[tokio::test]
async fn sizes_that_add_up_to_the_largest_i64_are_a_start_and_one_more_is_refused() {
    let app = AppState::new();
    let part = |size: i64, actual_size: i64| ObjectPartInfo { size, actual_size, ..Default::default() };
    let at_the_limit = ObjectInfo { parts: vec![part(i64::MAX - 1, 1), part(1, 1)], ..Default::default() };
    let start = CompressedStart::locate(app.host_ports(), &at_the_limit, 1, None).await.unwrap();
    assert_eq!((start.compressed_offset, start.first_part_index, start.part_skip), (i64::MAX - 1, 1, 0));
    let over = ObjectInfo { parts: vec![part(i64::MAX - 1, 1), part(2, 1)], ..Default::default() };
    assert!(CompressedStart::locate(app.host_ports(), &over, 1, None).await.is_err());
}
