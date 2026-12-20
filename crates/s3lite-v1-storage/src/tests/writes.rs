use super::{Pair, at, filled, s, told};
use s3lite_ports::ports::storage::{FileSource, RenameMove, StorageAPI};
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, ReadBuf};

/// A source that gives a few bytes and then fails.
struct Broken(usize);

impl AsyncRead for Broken {
    fn poll_read(mut self: Pin<&mut Self>, _: &mut Context<'_>, out: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        if self.0 == 0 {
            return Poll::Ready(Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe)));
        }
        out.put_slice(b"ab");
        self.0 -= 1;
        Poll::Ready(Ok(()))
    }
}

async fn created(storage: &dyn StorageAPI, pair: &Pair, origin: &str, path: (&str, &str), size: i64, bytes: &[u8]) -> String {
    let mut reader = bytes;
    let source = FileSource { size, reader: &mut reader };
    told(&storage.create_file(&pair.ctx, s(origin), at(path.0, path.1), source).await)
}

#[tokio::test]
async fn a_file_is_created_from_a_source() {
    let pair = filled().await;
    let large = vec![5_u8; 300_000];
    let cases: Vec<(&str, (&str, &str), i64, &[u8])> = vec![
        ("", ("bucket", "new/deep/f"), 4, b"data"),
        ("", ("bucket", "short"), 8, b"data"),
        ("", ("bucket", "long"), 2, b"data"),
        ("", ("bucket", "unsized"), -1, b"data"),
        ("", ("bucket", "empty"), 0, b""),
        ("", ("bucket", "large"), 300_000, &large),
        ("", ("bucket", "dir"), 4, b"data"),
        ("", ("missing", "f"), 4, b"data"),
        ("bucket", ("other", "f"), 4, b"data"),
        ("missing", ("other", "g"), 4, b"data"),
    ];
    for (origin, path, size, bytes) in cases {
        let old = created(&*pair.old, &pair, origin, path, size, bytes).await;
        let answer_of_new = created(&pair.new, &pair, origin, path, size, bytes).await;
        assert_eq!(old, answer_of_new, "{origin} {path:?} {size}");
        let (old, new) = both!(pair, read_all(s(path.0), s(path.1)));
        assert_eq!(told(&old), told(&new), "read {path:?}");
        // what a failed creation leaves behind is not compared: the old drive leaves all it wrote, this one what fits
        if let (Ok(old), Ok(new), "ok") = (old, new, answer_of_new.as_str()) {
            assert_eq!(old, new);
        }
    }
}

#[tokio::test]
async fn a_file_that_is_there_is_not_made_again_with_the_kind_of_the_failure_told_otherwise() {
    // a deviation: the old drive says the raw text of the system, this one the kind of the failure
    let pair = filled().await;
    for storage in [&*pair.old as &dyn StorageAPI, &pair.new] {
        assert_eq!(created(storage, &pair, "", ("bucket", "twice"), 4, b"data").await, "ok");
    }
    let old = created(&*pair.old, &pair, "", ("bucket", "twice"), 4, b"data").await;
    let new = created(&pair.new, &pair, "", ("bucket", "twice"), 4, b"data").await;
    assert_eq!((old.as_str(), new.as_str()), ("File exists (os error 17)", "entity already exists"));
    let (old, new) = both!(pair, read_all(s("bucket"), s("twice")));
    assert_eq!(old.unwrap(), new.unwrap());
}

#[tokio::test]
async fn a_source_that_fails_makes_no_file() {
    let pair = filled().await;
    let mut answers = Vec::new();
    for storage in [&*pair.old as &dyn StorageAPI, &pair.new] {
        let source = FileSource { size: 100, reader: &mut Broken(2) };
        answers.push(told(&storage.create_file(&pair.ctx, s(""), at("bucket", "broken"), source).await));
    }
    assert_eq!(answers[0], answers[1]);
    assert_ne!(answers[0], "ok");
}

#[tokio::test]
async fn the_directory_of_a_file_that_fails_in_the_tmp_volume_is_removed() {
    let pair = filled().await;
    let tmp = ".s3lite.sys/tmp";
    let mut listed = Vec::new();
    for storage in [&*pair.old as &dyn StorageAPI, &pair.new] {
        let answer = created(storage, &pair, "", (tmp, "upload/f"), 8, b"data").await;
        let names = storage.list_dir(&pair.ctx, s(""), at(tmp, ""), -1).await;
        listed.push((answer, names.map(|names| names.contains(&s("upload/"))).ok()));
    }
    assert_eq!(listed[0], listed[1]);
    assert_eq!(listed[1].1, Some(false));
}

fn moving(from: (&str, &str), to: (&str, &str)) -> RenameMove {
    RenameMove { src: at(from.0, from.1), dst: at(to.0, to.1) }
}

#[tokio::test]
async fn a_part_is_moved_with_its_record_beside_it() {
    let pair = filled().await;
    let (old, new) = both!(pair, write_all(s("bucket"), s("up/part.1"), b"part one".to_vec()));
    (old.unwrap(), new.unwrap());
    let steps = [
        (("bucket", "up/part.1"), ("other", "up2/part.1")),
        (("bucket", "up/part.1"), ("other", "up2/part.1")),
        (("bucket", "top"), ("other", "up2/part.1")),
        (("bucket", "top"), ("other", "up3/")),
        (("bucket", "dir/"), ("other", "up4/part.1")),
        (("bucket", "dir/a"), ("missing", "up4/part.1")),
        (("missing", "dir/a"), ("other", "up4/part.1")),
    ];
    for (from, to) in steps {
        let (old, new) = both!(pair, rename_part(moving(from, to), b"record".to_vec(), s("")));
        assert_eq!(told(&old), told(&new), "{from:?} {to:?}");
        for (volume, path) in [(from.0, from.1.to_string()), (to.0, to.1.to_string()), (to.0, format!("{}.meta", to.1))] {
            let (old, new) = both!(pair, read_all(s(volume), path.clone()));
            assert_eq!(told(&old), told(&new), "read {volume} {path}");
            if let (Ok(old), Ok(new)) = (old, new) {
                assert_eq!(old, new);
            }
        }
    }
}
