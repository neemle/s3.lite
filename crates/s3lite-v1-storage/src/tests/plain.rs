use super::{Pair, told};
use s3lite_ports::ports::storage::StorageAPI;

#[tokio::test]
async fn a_whole_file_is_written_and_read_back() {
    let pair = Pair::new();
    pair.old.make_vol(&pair.ctx, "bucket".to_string()).await.unwrap();
    pair.new.make_vol(&pair.ctx, "bucket".to_string()).await.unwrap();
    let long = "x".repeat(300);
    let cases = [("bucket", "dir/file"), ("bucket", "file"), ("bucket", long.as_str())];
    for (volume, path) in cases {
        let bytes = b"content".to_vec();
        let old = pair.old.write_all(&pair.ctx, volume.to_string(), path.to_string(), bytes.clone()).await;
        let new = pair.new.write_all(&pair.ctx, volume.to_string(), path.to_string(), bytes).await;
        assert_eq!(told(&old), told(&new), "write {volume} {path:.20}");
        let old = pair.old.read_all(&pair.ctx, volume.to_string(), path.to_string()).await;
        let new = pair.new.read_all(&pair.ctx, volume.to_string(), path.to_string()).await;
        assert_eq!(told(&old), told(&new), "read {volume} {path:.20}");
        if let (Ok(old), Ok(new)) = (old, new) {
            assert_eq!(old, new);
        }
    }
    let old = pair.old.read_all(&pair.ctx, "bucket".to_string(), "none".to_string()).await;
    let new = pair.new.read_all(&pair.ctx, "bucket".to_string(), "none".to_string()).await;
    assert_eq!(told(&old), told(&new));
    assert!(pair.new_path("bucket/dir/file").exists());
    // a deviation: the old drive tells a write into a volume that is not there by the error of the file system, this one
    // by the volume
    let old = pair.old.write_all(&pair.ctx, "missing".to_string(), "file".to_string(), Vec::new()).await;
    let new = pair.new.write_all(&pair.ctx, "missing".to_string(), "file".to_string(), Vec::new()).await;
    assert_eq!(told(&old), "No such file or directory (os error 2)");
    assert_eq!(told(&new), "volume not found");
    // and a path that climbs is refused here as access denied, where the old drive reaches the directory it names
    let new = pair.new.write_all(&pair.ctx, "bucket".to_string(), "..".to_string(), Vec::new()).await;
    assert_eq!(told(&new), "file access denied");
    let old = pair.old.read_all(&pair.ctx, "missing".to_string(), "file".to_string()).await;
    let new = pair.new.read_all(&pair.ctx, "missing".to_string(), "file".to_string()).await;
    assert_eq!(told(&old), told(&new));
}
