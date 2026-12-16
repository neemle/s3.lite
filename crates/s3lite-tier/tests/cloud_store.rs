//! The object store of a cloud tier, over a store in memory: what the GCS and Azure tiers put, read, list and remove
//! there, and how the faults of the provider are named.

use std::collections::HashMap;
use std::io::{self, ErrorKind};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use object_store::memory::InMemory;
use object_store::{Attribute, ObjectStore, ObjectStoreExt};
use s3lite_ports::cmd::{RemoteVersionID, WarmBackend, WarmBackendGetOpts};
use s3lite_tier::{CHUNK, CloudTier, WarmBackendAzure, WarmBackendGCS, access_tier};
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};

fn tier(store: &Arc<InMemory>, prefix: &str, storage_class: &str) -> CloudTier {
    CloudTier {
        store: store.clone(),
        bucket: "bucket".to_string(),
        prefix: prefix.to_string(),
        storage_class: storage_class.to_string(),
    }
}

fn source(data: &[u8]) -> Box<dyn AsyncRead + Unpin + Send> {
    Box::new(io::Cursor::new(data.to_vec()))
}

async fn read(backend: &dyn WarmBackend, key: &str, start_offset: i64, length: i64) -> Vec<u8> {
    let options = WarmBackendGetOpts { start_offset, length };
    let mut reader = backend
        .get_value(key, RemoteVersionID(String::new()), options)
        .await
        .expect("there");
    let mut data = Vec::new();
    reader.read_to_end(&mut data).await.expect("read");
    data
}

async fn ranges_are_read(backend: &dyn WarmBackend) {
    let ranges = [(0, 0, &b"0123456789"[..]), (2, 3, b"234"), (7, -1, b"789")];
    for (offset, length, expected) in ranges {
        assert_eq!(
            read(backend, "object", offset, length).await,
            expected,
            "{offset} {length}"
        );
    }
}

async fn assert_in_use(backend: &dyn WarmBackend, expected: bool) {
    assert_eq!(backend.in_use().await.expect("listed"), expected);
}

/// Both cloud backends put, read ranges of, find and remove an object below their prefix.
async fn exercise(backend: &dyn WarmBackend, store: &Arc<InMemory>) {
    assert_in_use(backend, false).await;
    backend.put("object", source(b"0123456789"), 10).await.expect("put");
    assert_in_use(backend, true).await;
    assert!(store.head(&"below/object".into()).await.is_ok());
    ranges_are_read(backend).await;
    backend
        .remove_entries("object", RemoteVersionID(String::new()))
        .await
        .expect("removed");
    assert_in_use(backend, false).await;
}

#[tokio::test]
async fn the_gcs_and_azure_tiers_keep_objects_below_their_prefix() {
    let store = Arc::new(InMemory::new());
    exercise(
        &WarmBackendGCS {
            tier: tier(&store, "below", ""),
        },
        &store,
    )
    .await;
    let azure = WarmBackendAzure {
        tier: tier(&store, "below", &access_tier("cool")),
    };
    exercise(&azure, &store).await;
    // the object is there again: the negative offset alone is what is refused
    azure.put("object", source(b"data"), 4).await.expect("put");
    let options = WarmBackendGetOpts {
        start_offset: -1,
        length: 1,
    };
    assert!(
        azure
            .get_value("object", RemoteVersionID(String::new()), options)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn an_upload_carries_its_metadata_and_storage_class() {
    let store = Arc::new(InMemory::new());
    let azure = WarmBackendAzure {
        tier: tier(&store, "", &access_tier("cool")),
    };
    let metadata = HashMap::from([("origin".to_string(), "test".to_string())]);
    azure
        .put_with_meta("object", source(b"data"), 4, metadata)
        .await
        .expect("put");
    let stored = store
        .get_opts(&"object".into(), Default::default())
        .await
        .expect("there");
    let class = stored
        .attributes
        .get(&Attribute::StorageClass)
        .map(|value| value.as_ref().to_string());
    assert_eq!(class.as_deref(), Some("Cool"));
    let origin = stored.attributes.get(&Attribute::Metadata("origin".into()));
    assert_eq!(origin.map(|value| value.as_ref()), Some("test"));
    assert_eq!(
        (access_tier("unknown"), access_tier("")),
        (String::new(), String::new())
    );
}

#[tokio::test]
async fn a_large_upload_goes_in_parts() {
    let store = Arc::new(InMemory::new());
    let gcs = WarmBackendGCS {
        tier: tier(&store, "", ""),
    };
    let data: Vec<u8> = (0..=250u8).cycle().take(2 * CHUNK + 5).collect();
    let length = i64::try_from(data.len()).expect("a length");
    gcs.put("large", source(&data), length).await.expect("put");
    assert!(read(&gcs, "large", 0, 0).await == data);
}

/// Gives so many bytes and then fails.
struct Failing(usize);

impl AsyncRead for Failing {
    fn poll_read(mut self: Pin<&mut Self>, _: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        if self.0 == 0 {
            return Poll::Ready(Err(ErrorKind::ConnectionReset.into()));
        }
        let length = self.0.min(buffer.remaining());
        buffer.initialize_unfilled_to(length).fill(1);
        buffer.advance(length);
        self.0 -= length;
        Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn a_source_that_fails_leaves_no_object() {
    let store = Arc::new(InMemory::new());
    let cloud = tier(&store, "", "");
    for given in [10, CHUNK + 10] {
        let failed = cloud
            .put("broken", Box::new(Failing(given)), i64::MAX, HashMap::new())
            .await;
        assert!(failed.is_err(), "{given}");
    }
    assert!(!cloud.in_use().await.expect("listed"));
}

#[tokio::test]
async fn a_missing_object_and_the_faults_of_the_provider_are_named() {
    let store = Arc::new(InMemory::new());
    let cloud = tier(&store, "", "");
    let missing = cloud.get("absent", 0, 0).await.err().expect("not there");
    assert!(missing.to_string().contains("absent"), "{missing}");
}

fn fault(text: &str) -> Box<dyn std::error::Error + Send + Sync> {
    text.to_string().into()
}

#[tokio::test]
async fn the_faults_of_the_provider_are_named() {
    let cloud = tier(&Arc::new(InMemory::new()), "", "");
    let path = || "p".to_string();
    let named = |error, object| cloud.to_object_error(error, object).to_string();
    let no_bucket = object_store::Error::Generic {
        store: "s",
        source: fault("NoSuchBucket"),
    };
    let bucket_gone = named(no_bucket, "object");
    let listing = object_store::Error::NotFound {
        path: path(),
        source: fault("gone"),
    };
    assert_eq!(named(listing, ""), bucket_gone);
    let denied = object_store::Error::PermissionDenied {
        path: path(),
        source: fault("no"),
    };
    let unknown = object_store::Error::Unauthenticated {
        path: path(),
        source: fault("who"),
    };
    assert_eq!(named(denied, "object"), named(unknown, "object"));
    let other = object_store::Error::Generic {
        store: "s",
        source: fault("something else"),
    };
    assert!(named(other, "object").contains("something else"));
}
