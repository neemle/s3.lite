use super::{Pair, told};
use s3lite_ports::ports::storage::{RenameMove, StorageAPI, StoragePath};
use s3lite_types::cmd::DeleteOptions;

/// The same call on both drives, the answers of the old one and of the new one.
macro_rules! both {
    ($pair:expr, $method:ident($($arg:expr),*)) => {{
        let old = $pair.old.$method(&$pair.ctx, $($arg.clone()),*).await;
        let new = $pair.new.$method(&$pair.ctx, $($arg.clone()),*).await;
        (old, new)
    }};
}

fn s(text: &str) -> String {
    text.to_string()
}

fn at(volume: &str, path: &str) -> StoragePath {
    StoragePath::new(volume, path)
}

/// Both drives hold a volume, the files below it, and a second volume.
async fn filled() -> Pair {
    let pair = Pair::new();
    for volume in ["bucket", "other"] {
        let (old, new) = both!(pair, make_vol(s(volume)));
        old.unwrap();
        new.unwrap();
    }
    for path in ["dir/a", "dir/b", "dir/sub/x", "top"] {
        let (old, new) = both!(pair, write_all(s("bucket"), s(path), b"data".to_vec()));
        old.unwrap();
        new.unwrap();
    }
    pair
}

fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names
}

#[tokio::test]
async fn a_directory_is_listed_whole_or_down_to_a_count() {
    let pair = filled().await;
    for (origin, volume, path, count) in [
        ("", "bucket", "dir", -1),
        ("", "bucket", "dir/", -1),
        ("", "bucket", "", -1),
        ("", "bucket", "dir", 2),
        ("", "bucket", "dir", 0),
        ("", "bucket", "none", -1),
        ("", "missing", "dir", -1),
        ("bucket", "bucket", "dir", -1),
        ("missing", "bucket", "dir", -1),
        ("", "bucket", "top", -1),
    ] {
        let (old, new) = both!(pair, list_dir(s(origin), at(volume, path), count));
        assert_eq!(told(&old), told(&new), "{origin:?} {volume} {path} {count}");
        if let (Ok(old), Ok(new)) = (old, new) {
            if count > 0 {
                assert_eq!(old.len(), new.len());
            } else {
                assert_eq!(sorted(old), sorted(new), "{path}");
            }
        }
    }
}

#[tokio::test]
async fn a_listing_that_is_canceled_is_not_made() {
    let pair = filled().await;
    pair.ctx.cancel();
    let (old, new) = both!(pair, list_dir(s(""), at("bucket", "dir"), -1));
    assert_eq!(told(&old), told(&new));
    assert!(new.is_err());
}

#[tokio::test]
async fn bytes_are_appended_to_a_file_that_is_there_or_not() {
    let pair = filled().await;
    for (volume, path) in [("bucket", "top"), ("bucket", "fresh"), ("bucket", "deep/er/file"), ("missing", "f")] {
        let (old, new) = both!(pair, append_file(s(volume), s(path), b"more".to_vec()));
        assert_eq!(told(&old), told(&new), "{volume} {path}");
        let (old, new) = both!(pair, read_all(s(volume), s(path)));
        assert_eq!(told(&old), told(&new), "read {volume} {path}");
        if let (Ok(old), Ok(new)) = (old, new) {
            assert_eq!(old, new);
        }
    }
}

#[tokio::test]
async fn appending_to_a_directory_and_reading_one_are_deviations() {
    let pair = filled().await;
    // a deviation: the old drive tells a directory used as a file by its kind, this one as a file that is not there
    let (old, new) = both!(pair, append_file(s("bucket"), s("dir"), b"more".to_vec()));
    assert_eq!(told(&old), "not of regular file type");
    assert_eq!(told(&new), "file not found");
    let (old, new) = both!(pair, read_all(s("bucket"), s("dir")));
    assert_eq!(told(&old), "not of regular file type");
    assert_eq!(told(&new), "file not found");
}

#[tokio::test]
async fn a_file_or_a_directory_is_renamed() {
    let pair = filled().await;
    let cases = [
        (("bucket", "top"), ("bucket", "moved")),
        (("bucket", "moved"), ("other", "deep/er/moved")),
        (("bucket", "dir/"), ("bucket", "dir2/")),
        (("bucket", "none"), ("bucket", "x")),
        (("bucket", "dir2/a"), ("bucket", "dir2/sub/")),
        (("bucket", "dir2/sub/"), ("bucket", "dir2/")),
        (("missing", "a"), ("bucket", "b")),
        (("bucket", "dir2/b"), ("missing", "b")),
    ];
    for ((from_volume, from), (to_volume, to)) in cases {
        let mv = RenameMove { src: at(from_volume, from), dst: at(to_volume, to) };
        let (old, new) = both!(pair, rename_file(mv));
        assert_eq!(told(&old), told(&new), "{from_volume}/{from} -> {to_volume}/{to}");
    }
    for (volume, path) in [("bucket", "dir2/b"), ("other", "deep/er/moved"), ("bucket", "dir2/sub/x")] {
        let (old, new) = both!(pair, read_all(s(volume), s(path)));
        assert_eq!(told(&old), told(&new), "after {volume}/{path}");
    }
}

#[tokio::test]
async fn a_path_is_deleted_with_what_is_below_it_when_that_is_asked() {
    let pair = filled().await;
    let options = |recursive, immediate| DeleteOptions { recursive, immediate, ..Default::default() };
    for (path, recursive, immediate) in [
        ("top", false, false),
        ("top", false, false),
        ("dir/a", false, true),
        ("dir", false, false),
        ("dir/", true, false),
        ("dir", true, true),
        ("none/deep", true, false),
    ] {
        let (old, new) = both!(pair, delete(s("bucket"), s(path), options(recursive, immediate)));
        assert_eq!(told(&old), told(&new), "{path} {recursive} {immediate}");
    }
    let (old, new) = both!(pair, delete(s("missing"), s("a"), options(true, false)));
    assert_eq!(told(&old), told(&new));
    let (old, new) = both!(pair, list_dir(s(""), at("bucket", ""), -1));
    assert_eq!(sorted(old.unwrap()), sorted(new.unwrap()));
}

#[tokio::test]
async fn paths_are_deleted_in_bulk() {
    let pair = filled().await;
    let sets = [vec![s("dir/a"), s("top")], vec![s("dir/sub/x")], vec![s("dir/")]];
    for paths in sets {
        let (old, new) = both!(pair, delete_bulk(s("bucket"), paths));
        assert_eq!(told(&old), told(&new), "{paths:?}");
    }
    let (old, new) = both!(pair, delete_bulk(s("missing"), vec![s("a")]));
    assert_eq!(told(&old), told(&new));
    // a deviation: a path that is not there is told by the old drive as the failed move to its trash, here it is gone
    let (old, new) = both!(pair, delete_bulk(s("bucket"), vec![s("none")]));
    assert_eq!(told(&old), "rename ");
    assert_eq!(told(&new), "ok");
    let (old, new) = both!(pair, list_dir(s(""), at("bucket", ""), -1));
    assert_eq!(sorted(old.unwrap()), sorted(new.unwrap()));
}

#[tokio::test]
async fn files_are_looked_at_by_name_or_by_pattern() {
    let pair = filled().await;
    for (volume, path, glob) in [
        ("bucket", "top", false),
        ("bucket", "dir", false),
        ("bucket", "none", false),
        ("bucket", "dir/*", true),
        ("bucket", "dir/**", true),
        ("bucket", "dir/?", true),
        ("bucket", "nothing/*", true),
        ("missing", "a", false),
        ("missing", "a*", true),
    ] {
        let (old, new) = both!(pair, stat_info_file(s(volume), s(path), glob));
        assert_eq!(told(&old), told(&new), "{volume} {path} {glob}");
        if let (Ok(old), Ok(new)) = (old, new) {
            let seen = |stats: Vec<s3lite_types::cmd::StatInfo>| {
                let mut seen: Vec<(String, i64, bool)> = stats.into_iter().map(|stat| (stat.name, stat.size, stat.dir)).collect();
                seen.sort();
                seen
            };
            assert_eq!(seen(old), seen(new), "{path}");
        }
    }
}
