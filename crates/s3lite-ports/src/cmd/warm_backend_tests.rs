use super::*;
use std::collections::HashMap;
use std::io::Cursor;
use tokio::io::{AsyncRead, AsyncReadExt};

type Reader = Box<dyn AsyncRead + Send + Unpin>;

#[derive(Default)]
struct ProbeTier {
    removed: parking_lot::Mutex<Vec<String>>,
    put_error: parking_lot::Mutex<Option<anyhow::Error>>,
    get_error: parking_lot::Mutex<Option<anyhow::Error>>,
    remove_error: parking_lot::Mutex<Option<anyhow::Error>>,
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
        if let Some(error) = self.put_error.lock().take() {
            return Err(error);
        }
        Ok(RemoteVersionID("probe-version".into()))
    }

    async fn get_value(&self, name: &str, version: RemoteVersionID, range: WarmBackendGetOpts) -> Result<Reader> {
        assert_eq!(name, PROBE_OBJECT);
        assert!(version.0.is_empty());
        assert_eq!((range.start_offset, range.length), (0, 0));
        if let Some(error) = self.get_error.lock().take() {
            return Err(error);
        }
        Ok(Box::new(Cursor::new(b"s3.lite!")))
    }

    async fn remove_entries(&self, name: &str, version: RemoteVersionID) -> Result<()> {
        assert_eq!(name, PROBE_OBJECT);
        self.removed.lock().push(version.0);
        self.remove_error.lock().take().map_or(Ok(()), Err)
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

#[tokio::test]
async fn a_missing_bucket_or_invalid_signature_is_reported_and_the_probe_is_removed() {
    use s3lite_types::cmd::SignatureDoesNotMatch;
    use s3lite_types::cmd::storage_errors::StorageError;

    for (error, expected) in [
        (anyhow::Error::new(StorageError::VolumeNotFound), &*ERR_TIER_BUCKET_NOT_FOUND),
        (anyhow::Error::new(SignatureDoesNotMatch {}), &*ERR_TIER_INVALID_CREDENTIALS),
    ] {
        let tier = ProbeTier::default();
        *tier.get_error.lock() = Some(error);
        let failure = check_warm_backend(&tier).await.unwrap_err();
        let admin = failure.downcast_ref::<AdminError>().unwrap();
        assert_eq!((&admin.code, admin.status_code), (&expected.code, 400));
        assert_eq!(*tier.removed.lock(), ["probe-version"]);
    }
}

#[tokio::test]
async fn connection_failure_preserves_the_backend_error_and_does_not_attempt_removal() {
    let offline = || anyhow::Error::new(BackendDown { err: "tier unavailable".into() });
    let tier = ProbeTier::default();
    *tier.put_error.lock() = Some(offline());
    let error = check_warm_backend(&tier).await.unwrap_err();
    assert!(error.is::<BackendDown>());
    assert!(!err_is_tier_perm_error(&error));
    *tier.get_error.lock() = Some(offline());
    let error = check_warm_backend(&tier).await.unwrap_err();
    assert!(error.is::<BackendDown>());
    assert!(tier.removed.lock().is_empty());
}

#[tokio::test]
async fn tier_permissions_are_reported_for_the_operation_that_failed() {
    let tier = ProbeTier::default();
    let checks = [
        (&tier.put_error, TIER_PUT, "PUT"),
        (&tier.get_error, TIER_GET, "GET"),
        (&tier.remove_error, TIER_DELETE, "DELETE"),
    ];
    for (fault, operation, name) in checks {
        *fault.lock() = Some(anyhow::anyhow!("permission denied"));
        let error = check_warm_backend(&tier).await.unwrap_err();
        assert_eq!(error.downcast_ref::<TierPermErr>().unwrap().op, operation);
        assert_eq!(error.to_string(), format!("failed to perform {name}: permission denied"));
        assert!(err_is_tier_perm_error(&error.context("tier validation")));
    }
    assert_eq!(*tier.removed.lock(), ["probe-version", "probe-version"]);
    assert_eq!(RemoteVersionID("probe-version".into()).to_string(), "probe-version");
    assert_eq!(TierOp::default().to_string(), "UNKNOWN");
}
