use super::{Pair, told};
use s3lite_ports::ports::storage::StorageAPI;

#[tokio::test]
async fn a_whole_file_is_written_and_read_back() {
    let pair = Pair::new();
    pair.old.make_vol(&pair.ctx, "bucket".to_string()).await.unwrap();
    pair.new.make_vol(&pair.ctx, "bucket".to_string()).await.unwrap();
    let long = "x".repeat(300);
    let cases = [("bucket", "dir/file"), ("bucket", "file"), ("missing", "file"), ("bucket", long.as_str()), ("bucket", "..")];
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
}
