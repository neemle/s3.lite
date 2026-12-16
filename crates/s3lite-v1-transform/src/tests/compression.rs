use super::spelled;
use super::support::{entries, transform, version};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use s3lite_ports::ports::transform::{CompressionFormat, EncryptionFormat};
use s3lite_stored_model::{CompressedPart, Compression, Entries, Parts, ReadPlan, TransformError};

const SCHEME: (&str, &str) = ("X-S3lite-Internal-compression", "klauspost/compress/s2");
const MIB: i64 = 1 << 20;

fn parts(stored: &[i64], client: Option<&[i64]>) -> Parts {
    Parts {
        stored_sizes: stored.to_vec(),
        client_sizes: client.map(<[i64]>::to_vec),
        ..Parts::default()
    }
}

fn size_of(system: Entries, parts: Parts, size: i64) -> Result<i64, TransformError> {
    let mut held = version();
    held.system = Some(system);
    held.parts = parts;
    held.size = size;
    transform().actual_size(&held)
}

#[test]
fn a_version_is_compressed_when_it_names_a_known_scheme() {
    let read = |system: &[(&str, &str)]| transform().read_compression(&entries(system));
    assert_eq!(read(&[]), Ok(None));
    assert_eq!(read(&[SCHEME]), Ok(Some(Compression::S2)));
    let snappy = (spelled("X-{V}-Internal-compression"), "golang/snappy/LZ77");
    assert_eq!(read(&[snappy]), Ok(Some(Compression::Snappy)));
    let other = ("X-S3lite-Internal-compression", "zstd");
    assert_eq!(read(&[other]), Err(TransformError::Unsupported("compression scheme")));
}

#[test]
fn a_writer_adds_the_scheme_and_the_client_size() {
    let written = vec![transform().compression_entry(), transform().actual_size_entry(12_345)];
    let wanted = entries(&[SCHEME, ("X-S3lite-Internal-actual-size", "12345")]);
    assert_eq!(written, wanted);
}

#[test]
fn a_recorded_actual_size_goes_first() {
    let size = |recorded| {
        let system = entries(&[SCHEME, ("X-S3lite-Internal-actual-size", recorded)]);
        size_of(system, parts(&[10], Some(&[100])), 10)
    };
    assert_eq!(size("7"), Ok(7));
    assert_eq!(size("-1"), Ok(-1));
    assert_eq!(size(""), Ok(100));
    assert_eq!(size("many"), Err(TransformError::Damaged("actual size")));
}

#[test]
fn a_compressed_version_adds_up_the_client_sizes_of_its_parts() {
    let size = |held| size_of(entries(&[SCHEME]), held, 30);
    assert_eq!(size(parts(&[10, 20], Some(&[100, 200]))), Ok(300));
    assert_eq!(size(parts(&[10], Some(&[-1]))), Ok(-1));
    let damaged = Err(TransformError::Damaged("part size"));
    assert_eq!(size(parts(&[10], None)), damaged);
    assert_eq!(size(parts(&[10, 20], Some(&[0, 0]))), damaged);
    assert_eq!(size(parts(&[1, 1], Some(&[i64::MAX, i64::MAX]))), damaged);
    let empty = size_of(entries(&[SCHEME]), Parts::default(), 0);
    assert_eq!(empty, Ok(0));
}

fn customer_entries() -> Entries {
    let named = |name: &str, value: String| {
        let name = format!("X-S3lite-Internal-Server-Side-Encryption-{name}");
        (name.into_bytes(), value.into_bytes())
    };
    vec![
        named("Iv", STANDARD.encode([1; 32])),
        named("Seal-Algorithm", "DAREv2-HMAC-SHA256".to_string()),
        named("Sealed-Key", STANDARD.encode([2; 64])),
    ]
}

#[test]
fn an_encrypted_version_adds_up_the_decrypted_sizes_of_its_parts() {
    let stored = i64::try_from(transform().encrypted_size(100).expect("size")).expect("small");
    let two = parts(&[stored, stored], None);
    assert_eq!(size_of(customer_entries(), two, 2 * stored), Ok(200));
    for broken in [-1, 7] {
        let size = size_of(customer_entries(), parts(&[broken], None), broken);
        assert!(matches!(size, Err(TransformError::Damaged(_))), "{broken}");
    }
    let mut lone = customer_entries();
    lone.truncate(1);
    let size = size_of(lone, Parts::default(), 0);
    assert_eq!(size, Err(TransformError::Damaged("no sealed key")));
}

#[test]
fn an_encrypted_version_without_parts_derives_its_size_from_the_stored_one() {
    let stored = i64::try_from(transform().encrypted_size(100).expect("size")).expect("small");
    let size = |stored| size_of(customer_entries(), Parts::default(), stored);
    assert_eq!(size(stored), Ok(100));
    assert_eq!(size(-1), Err(TransformError::Damaged("size")));
    assert_eq!(size(7), Err(TransformError::Damaged("encrypted size")));
}

#[test]
fn an_encrypted_version_reads_a_recorded_size_unless_it_is_empty() {
    let stored = i64::try_from(transform().encrypted_size(100).expect("size")).expect("small");
    for (recorded, wanted) in [("7", 7), ("", 100)] {
        let mut system = customer_entries();
        system.extend(entries(&[("X-S3lite-Internal-actual-size", recorded)]));
        let size = size_of(system, parts(&[stored], None), stored);
        assert_eq!(size, Ok(wanted), "{recorded}");
    }
}

#[test]
fn decrypted_sizes_that_overflow_are_damaged() {
    let stored = i64::try_from(transform().encrypted_size(1 << 48).expect("size")).expect("fits");
    let size = size_of(customer_entries(), parts(&vec![stored; 40_000], None), 1);
    assert_eq!(size, Err(TransformError::Damaged("part size")));
}

#[test]
fn any_other_version_has_its_stored_size_whatever_it_records() {
    assert_eq!(size_of(Entries::new(), Parts::default(), 42), Ok(42));
    assert_eq!(size_of(Entries::new(), Parts::default(), -1), Ok(-1));
    let recorded = entries(&[("X-S3lite-Internal-actual-size", "7")]);
    assert_eq!(size_of(recorded, parts(&[42], Some(&[9])), 42), Ok(42));
    let bare = version();
    assert_eq!(transform().actual_size(&bare), Ok(0));
}

/// A zig-zag varint.
fn varint(out: &mut Vec<u8>, value: i64) {
    let mut rest = ((value << 1) ^ (value >> 63)) as u64;
    while rest >= 0x80 {
        out.push((rest as u8) | 0x80);
        rest >>= 7;
    }
    out.push(rest as u8);
}

/// The stored index of entries at every MiB with these compressed offsets (node 3C section 5).
fn index(total: i64, compressed: &[i64]) -> Vec<u8> {
    let mut out = Vec::new();
    for value in [total, -1, MIB, compressed.len() as i64] {
        varint(&mut out, value);
    }
    out.push(0);
    let mut step = MIB / 2;
    let mut previous = None;
    for offset in compressed {
        match previous {
            None => varint(&mut out, *offset),
            Some(previous) => {
                let error = offset - (previous + step);
                varint(&mut out, error);
                step += error / 2;
            }
        }
        previous = Some(*offset);
    }
    out
}

/// The full index chunk around the stored fields.
fn chunk(stored: &[u8]) -> Vec<u8> {
    let length = 6 + stored.len() + 10;
    let mut out = vec![0x99, length as u8, (length >> 8) as u8, (length >> 16) as u8];
    out.extend_from_slice(b"s2idx\0");
    out.extend_from_slice(stored);
    out.extend_from_slice(&(length as u32 + 4).to_le_bytes());
    out.extend_from_slice(b"\0xdi2s");
    out
}

#[test]
fn an_index_is_kept_only_above_eight_mebibytes_and_without_its_framing() {
    let stored = index(9 * MIB, &[0, 400]);
    let kept = transform().stored_index(8_388_609, &chunk(&stored));
    assert_eq!(kept, Some(stored.clone()));
    assert_eq!(transform().stored_index(8_388_608, &chunk(&stored)), None);
    assert_eq!(transform().stored_index(8_388_609, b"no index"), None);
}

fn part(stored: u64, actual: u64, index: Option<&[u8]>) -> CompressedPart<'_> {
    CompressedPart {
        stored_size: stored,
        actual_size: actual,
        index,
    }
}

fn plan(first_part: usize, stored_offset: u64, stored_length: u64, skips: (u32, u64, u64)) -> ReadPlan {
    let (sequence, skip_stream, skip_content) = skips;
    ReadPlan {
        first_part,
        stored_offset,
        stored_length,
        sequence,
        skip_stream,
        skip_content,
    }
}

#[test]
fn a_compressed_read_starts_at_the_last_index_entry_before_it() {
    let index = index(3 * MIB, &[0, 400, 800]);
    let parts = [part(1_000, 3 << 20, Some(&index)), part(500, 1_000, None)];
    let read = |offset| transform().plan_compressed_read(&parts, false, offset);
    assert_eq!(read(0), Ok(plan(0, 0, 1_500, (0, 0, 0))));
    assert_eq!(read(2_097_200), Ok(plan(0, 800, 700, (0, 0, 48))));
    assert_eq!(read(1_048_575), Ok(plan(0, 0, 1_500, (0, 0, 1_048_575))));
    assert_eq!(read((3 << 20) + 3), Ok(plan(1, 1_000, 500, (0, 0, 3))));
}

#[test]
fn an_encrypted_compressed_read_starts_at_the_package_of_the_index_entry() {
    let index = index(2 * MIB, &[0, 70_000]);
    let parts = [part(200, 10, None), part(200_000, 2 << 20, Some(&index))];
    let read = transform().plan_compressed_read(&parts, true, 10 + 1_048_580);
    assert_eq!(read, Ok(plan(1, 200 + 65_568, 200_000 - 65_568, (1, 4_464, 4))));
}

#[test]
fn an_unusable_index_means_reading_from_the_start_of_the_part() {
    let beyond = index(2 * MIB, &[0, 5_000]);
    let short = index(MIB, &[0]);
    let unusable: [Option<&[u8]>; 4] = [None, Some(b"\xff"), Some(&beyond), Some(&short)];
    for index in unusable {
        let parts = [part(1_000, 2 << 20, index)];
        let read = transform().plan_compressed_read(&parts, false, 1_500_000);
        assert_eq!(read, Ok(plan(0, 0, 1_000, (0, 0, 1_500_000))));
    }
}

#[test]
fn a_read_from_the_first_byte_of_a_part_takes_no_index() {
    let index = index(2 * MIB, &[100, 5_000]);
    let parts = [part(200, 10, None), part(10_000, 2 << 20, Some(&index))];
    let read = |offset| transform().plan_compressed_read(&parts, false, offset);
    assert_eq!(read(10), Ok(plan(1, 200, 10_000, (0, 0, 0))));
    assert_eq!(read(11), Ok(plan(1, 300, 9_900, (0, 0, 1))));
}

#[test]
fn an_empty_compressed_object_is_read_as_nothing_from_its_start() {
    let parts = [part(10, 0, None)];
    let read = |offset| transform().plan_compressed_read(&parts, false, offset);
    assert_eq!(read(0), Ok(plan(0, 0, 0, (0, 0, 0))));
    assert_eq!(read(1), Err(TransformError::OutOfRange));
}

#[test]
fn a_compressed_read_past_the_end_or_over_impossible_sizes_is_refused() {
    let read = |parts: &[CompressedPart<'_>], offset| transform().plan_compressed_read(parts, false, offset);
    assert_eq!(read(&[part(10, 100, None)], 100), Err(TransformError::OutOfRange));
    let damaged = Err(TransformError::Damaged("part size"));
    let actual_overflow = [part(1, u64::MAX, None), part(1, 100, None)];
    assert_eq!(read(&actual_overflow, u64::MAX), damaged);
    let stored_overflow = [part(u64::MAX, 100, None), part(1, 100, None)];
    assert_eq!(read(&stored_overflow, 0), damaged);
}
