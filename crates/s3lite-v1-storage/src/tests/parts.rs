use super::{Pair, filled, s};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::ObjectPartInfo;

async fn with_parts() -> Pair {
    let pair = filled().await;
    let good = ObjectPartInfo { number: 1, size: 5, actual_size: 5, e_tag: s("abc"), ..Default::default() };
    let record = good.encode_msg(Vec::new());
    let files = [
        ("up/part.1", b"12345".to_vec()),
        ("up/part.1.meta", record.clone()),
        ("up/part.2.meta", record),
        ("up/part.3", b"12345".to_vec()),
        ("up/part.4", b"12345".to_vec()),
        ("up/part.4.meta", b"not a record".to_vec()),
    ];
    for (path, bytes) in files {
        let (old, new) = both!(pair, write_all(s("bucket"), s(path), bytes));
        (old.unwrap(), new.unwrap());
    }
    pair
}

async fn summary(storage: &dyn StorageAPI, pair: &Pair, volume: &str, paths: &[&str]) -> Vec<String> {
    let paths = paths.iter().map(|path| s(path)).collect();
    let parts = match storage.read_parts(&pair.ctx, s(volume), paths).await {
        Ok(parts) => parts,
        Err(error) => return vec![error.to_string()],
    };
    parts
        .into_iter()
        .map(|part| {
            let part = part.unwrap();
            let error = part.error.split('/').next().unwrap_or_default().to_string();
            format!("{error:?} {} {} {} {}", part.number, part.size, part.actual_size, part.e_tag)
        })
        .collect()
}

#[tokio::test]
async fn the_records_of_parts_are_read_and_what_fails_is_told_in_the_part() {
    let pair = with_parts().await;
    let sets: [(&str, &[&str]); 4] = [
        ("bucket", &["up/part.1.meta", "up/part.2.meta", "up/part.3.meta", "up/part.4.meta", "up/part.9.meta"]),
        ("bucket", &[]),
        ("bucket", &["part.1.meta"]),
        ("bucket", &["up/part.x.meta", "up/part..meta"]),
    ];
    for (volume, paths) in sets {
        let old = summary(&*pair.old, &pair, volume, paths).await;
        let new = summary(&pair.new, &pair, volume, paths).await;
        assert_eq!(old, new, "{volume} {paths:?}");
    }
}

#[tokio::test]
async fn the_parts_of_a_volume_that_is_not_there_say_so_in_the_words_of_the_drive() {
    // a deviation: the old drive tells the failure of the system that it met, this one that the volume is not there
    let pair = with_parts().await;
    let old = summary(&*pair.old, &pair, "missing", &["up/part.1.meta"]).await;
    let new = summary(&pair.new, &pair, "missing", &["up/part.1.meta"]).await;
    assert_eq!(old, ["\"lstat \" 1 0 0 "]);
    assert_eq!(new, ["\"volume not found\" 1 0 0 "]);
}

#[tokio::test]
async fn a_record_path_with_no_number_is_a_missing_file_here_and_a_missing_part_there() {
    // a deviation: the old drive looks for the part `part.0` and finds none, this one finds no record
    let pair = with_parts().await;
    let old = summary(&*pair.old, &pair, "bucket", &["up/odd"]).await;
    let new = summary(&pair.new, &pair, "bucket", &["up/odd"]).await;
    assert_eq!(old, ["\"part file not found\" 0 0 0 "]);
    assert_eq!(new, ["\"file not found\" 0 0 0 "]);
}

#[tokio::test]
async fn parts_are_not_read_when_the_call_is_canceled() {
    let pair = with_parts().await;
    pair.ctx.cancel();
    let old = summary(&*pair.old, &pair, "bucket", &["up/part.1.meta"]).await;
    let new = summary(&pair.new, &pair, "bucket", &["up/part.1.meta"]).await;
    assert_eq!(old, new);
    assert_eq!(new, ["context canceled"]);
}
