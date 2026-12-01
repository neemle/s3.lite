use super::*;
use std::collections::HashMap;
use std::io::Cursor;
use tokio::io::{AsyncRead, AsyncReadExt};

type Reader = Box<dyn AsyncRead + Send + Unpin>;

#[derive(Default)]
struct ProbeTier {
    removed: parking_lot::Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl WarmBackend for ProbeTier {
    async fn put(&self, name: &str, reader: Reader, length: i64) -> Result<RemoteVersionID> {
        self.put_with_meta(name, reader, length, HashMap::new()).await
    }

    async fn put_with_meta(
        &self,
        name: &str,
        mut reader: Reader,
        length: i64,
        metadata: HashMap<String, String>,
    ) -> Result<RemoteVersionID> {
        assert_eq!(name, PROBE_OBJECT);
        assert!(metadata.is_empty());
        let mut contents = Vec::new();
        reader.read_to_end(&mut contents).await?;
        anyhow::ensure!(length == contents.len() as i64, "probe declared {length} bytes, received {}", contents.len());
        assert_eq!(contents, b"s3.lite!");
        Ok(RemoteVersionID("probe-version".into()))
    }

    async fn get_value(&self, name: &str, version: RemoteVersionID, range: WarmBackendGetOpts) -> Result<Reader> {
        assert_eq!(name, PROBE_OBJECT);
        assert!(version.0.is_empty());
        assert_eq!((range.start_offset, range.length), (0, 0));
        Ok(Box::new(Cursor::new(b"s3.lite!")))
    }

    async fn remove_entries(&self, name: &str, version: RemoteVersionID) -> Result<()> {
        assert_eq!(name, PROBE_OBJECT);
        self.removed.lock().push(version.0);
        Ok(())
    }

    async fn in_use(&self) -> Result<bool> {
        Ok(false)
    }
}

#[tokio::test]
async fn a_tier_probe_declares_the_full_payload_size_and_removes_the_uploaded_version() {
    let tier = ProbeTier::default();
    check_warm_backend(&tier).await.unwrap();
    assert_eq!(*tier.removed.lock(), ["probe-version"]);
}
