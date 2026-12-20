use super::{Pair, at, filled, s, told};
use s3lite_ports::ports::storage::{FileSlice, StorageAPI};
use s3lite_types::reloc::erasure::{BitrotAlgorithm, BitrotVerifier};
use tokio::io::AsyncReadExt;

/// A pair that holds a file of ten known bytes and a large one.
async fn with_files() -> Pair {
    let pair = filled().await;
    for (path, bytes) in [("ten", b"0123456789".to_vec()), ("large", (0..1_000_000_u32).map(|n| (n % 251) as u8).collect())] {
        let (old, new) = both!(pair, write_all(s("bucket"), s(path), bytes));
        old.unwrap();
        new.unwrap();
    }
    pair
}

async fn ranged(storage: &dyn StorageAPI, pair: &Pair, volume: &str, path: &str, offset: i64, room: usize) -> (String, Vec<u8>) {
    let mut buffer = vec![0_u8; room];
    let answer = storage.read_file(&pair.ctx, at(volume, path), FileSlice { offset, buf: &mut buffer }, None).await;
    let count = answer.as_ref().map_or(0, |count| usize::try_from(*count).unwrap());
    (format!("{} {:?}", told(&answer), answer.as_ref().ok()), buffer[..count].to_vec())
}

#[tokio::test]
async fn a_range_of_a_file_is_read_into_a_buffer() {
    let pair = with_files().await;
    for (volume, path, offset, room) in [
        ("bucket", "ten", 0, 10),
        ("bucket", "ten", 3, 4),
        ("bucket", "ten", 8, 10),
        ("bucket", "ten", 10, 4),
        ("bucket", "ten", 20, 4),
        ("bucket", "ten", 0, 0),
        ("bucket", "ten", -1, 4),
        ("bucket", "none", 0, 4),
        ("missing", "ten", 0, 4),
        ("bucket", "large", 5, 300_000),
    ] {
        let old = ranged(&*pair.old, &pair, volume, path, offset, room).await;
        let new = ranged(&pair.new, &pair, volume, path, offset, room).await;
        assert_eq!(old, new, "{volume} {path} {offset} {room}");
    }
}

#[tokio::test]
async fn a_directory_read_as_a_file_is_a_file_that_is_not_there_what_the_old_one_does_not_say() {
    // a deviation: the old drive tells the kind of what it found, this one the file that is not there
    let pair = with_files().await;
    let old = ranged(&*pair.old, &pair, "bucket", "dir", 0, 4).await;
    let new = ranged(&pair.new, &pair, "bucket", "dir", 0, 4).await;
    assert_eq!((old.0.as_str(), new.0.as_str()), ("not of regular file type None", "file not found None"));
    let old = streamed(&*pair.old, &pair, "dir", 0, 4).await;
    let new = streamed(&pair.new, &pair, "dir", 0, 4).await;
    assert_eq!((old.0.as_str(), new.0.as_str()), ("not of regular file type", "file not found"));
}

#[tokio::test]
async fn a_read_with_a_verifier_is_answered_by_the_storage_behind() {
    let pair = with_files().await;
    for storage in [&*pair.old as &dyn StorageAPI, &pair.new] {
        let mut verifier = BitrotVerifier { algorithm: BitrotAlgorithm(1), sum: vec![0; 32] };
        let mut buffer = [0_u8; 10];
        let slice = FileSlice { offset: 0, buf: &mut buffer };
        let answer = storage.read_file(&pair.ctx, at("bucket", "ten"), slice, Some(&mut verifier)).await;
        assert!(answer.is_err());
    }
}

async fn streamed(storage: &dyn StorageAPI, pair: &Pair, path: &str, offset: i64, length: i64) -> (String, Vec<u8>) {
    let stream = storage.read_file_stream(&pair.ctx, at("bucket", path), offset, length).await;
    let told_of = told(&stream);
    let mut bytes = Vec::new();
    if let Ok(mut stream) = stream {
        stream.read_to_end(&mut bytes).await.unwrap();
    }
    (told_of, bytes)
}

#[tokio::test]
async fn a_stream_of_a_file_has_the_range_that_is_asked() {
    let pair = with_files().await;
    for (path, offset, length) in [
        ("ten", 0, 10),
        ("ten", 3, 4),
        ("ten", 0, -1),
        ("ten", 10, 0),
        ("ten", 5, 6),
        ("ten", 0, 11),
        ("ten", -1, 4),
        ("none", 0, 4),
        ("large", 0, -1),
        ("large", 100_000, 700_000),
    ] {
        let old = streamed(&*pair.old, &pair, path, offset, length).await;
        let new = streamed(&pair.new, &pair, path, offset, length).await;
        assert_eq!(old, new, "{path} {offset} {length}");
    }
}

#[tokio::test]
async fn a_stream_with_no_length_starts_at_its_offset_what_the_old_one_does_not() {
    // a deviation: the old drive hands out the whole file when the length is below 0, whatever the offset is
    let pair = with_files().await;
    let old = streamed(&*pair.old, &pair, "ten", 4, -1).await;
    let new = streamed(&pair.new, &pair, "ten", 4, -1).await;
    assert_eq!(old.1, b"0123456789");
    assert_eq!(new.1, b"456789");
}

#[tokio::test]
async fn a_stream_that_is_dropped_before_its_end_lets_go_of_the_file() {
    let pair = with_files().await;
    let mut stream = pair.new.read_file_stream(&pair.ctx, at("bucket", "large"), 0, -1).await.unwrap();
    let mut head = [0_u8; 10];
    stream.read_exact(&mut head).await.unwrap();
    assert_eq!(head, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
    drop(stream);
}
