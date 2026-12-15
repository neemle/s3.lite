//! The keys of the stored bucket metadata document, on a volume of our own and on one another server reads too.
use s3lite_bucket_types::{ObjectIO, new_bucket_metadata};
use anyhow::Result;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_ports::ports::object::{ObjectRef, ReadRequest};
use s3lite_time::Timestamp;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use std::sync::Mutex;
use tokio_util::sync::CancellationToken;

#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;

/// Keeps what was put last.
struct Volume {
    dirs: SysDirs,
    written: Mutex<Vec<u8>>,
}

#[async_trait]
impl ObjectIO for Volume {
    fn store_sys_dirs(&self) -> &SysDirs {
        &self.dirs
    }

    async fn get_object_n_info(&self, _: &CancellationToken, _: ObjectRef<'_>, _: ReadRequest, _: ObjectOptions) -> Result<GetObjectReader> {
        anyhow::bail!("a save does not read")
    }

    async fn put_object(&self, _: &CancellationToken, _: ObjectRef<'_>, data: &mut PutObjReader, _: ObjectOptions) -> Result<ObjectInfo> {
        let mut bytes = Vec::new();
        let mut source = data.reader.as_ref().expect("the reader of the document").as_ref();
        std::io::Read::read_to_end(&mut source, &mut bytes)?;
        *self.written.lock().unwrap() = bytes;
        Ok(ObjectInfo::default())
    }
}

/// The keys of the document that a save of a bucket writes to the volume `dirs`, the CORS removed at `removed_at`.
async fn stored_keys(dirs: SysDirs, removed_at: Option<Timestamp>) -> Vec<String> {
    let volume = Volume { dirs, written: Mutex::default() };
    let mut metadata = new_bucket_metadata("photos");
    metadata.created = Timestamp::from_secs_nanos(1_000, 0);
    if let Some(at) = removed_at {
        metadata.cors_config_updated_at = at;
    }
    metadata.save(s3lite_host_ports::HostBed::new().ports(), &Ctx::background(), &volume).await.unwrap();

    let bytes = volume.written.lock().unwrap().clone();
    let (count, mut rest) = s3lite_msgp::read_map_header_bytes(&bytes[4..]).unwrap();
    let mut keys = Vec::new();
    for _ in 0..count {
        let (key, value) = s3lite_msgp::read_string_bytes(rest).unwrap();
        rest = s3lite_msgp::skip(value).unwrap();
        keys.push(key);
    }
    assert!(rest.is_empty(), "the header counts every pair");
    keys
}

fn shared() -> SysDirs {
    SysDirs::for_vendor(&vendor_fixture::compat_vendor())
}

#[tokio::test]
async fn a_shared_volume_document_of_a_bucket_without_cors_has_no_cors_keys() {
    let own = stored_keys(SysDirs::standard(), None).await;
    let without_cors: Vec<String> = own.iter().filter(|key| !key.starts_with("CorsConfig")).cloned().collect();

    assert_eq!(own.len(), without_cors.len() + 2, "a volume of our own keeps every key");
    assert_eq!(stored_keys(shared(), None).await, without_cors, "the other keys in the same order");
}

#[tokio::test]
async fn a_shared_volume_document_keeps_the_time_cors_was_removed() {
    let keys = stored_keys(shared(), Some(Timestamp::from_secs_nanos(2_000, 0))).await;

    assert!(keys.iter().any(|key| key == "CorsConfigXML"));
    assert!(keys.iter().any(|key| key == "CorsConfigUpdatedAt"));
}

// A replicated removal may carry the time the bucket was created: without its time on the drive, a configuration of that
// time that arrives late would be taken and would bring the removed rules back.
#[tokio::test]
async fn a_shared_volume_document_keeps_a_removal_stamped_with_the_creation_time() {
    let keys = stored_keys(shared(), Some(Timestamp::from_secs_nanos(1_000, 0))).await;

    assert!(keys.iter().any(|key| key == "CorsConfigUpdatedAt"));
}

#[tokio::test]
async fn a_shared_volume_document_keeps_the_cors_rules_of_a_bucket_that_has_them() {
    let volume = Volume { dirs: shared(), written: Mutex::default() };
    let rules = b"<CORSConfiguration><CORSRule><AllowedMethod>GET</AllowedMethod><AllowedOrigin>*</AllowedOrigin></CORSRule></CORSConfiguration>".to_vec();
    let mut metadata = new_bucket_metadata("photos");
    metadata.cors_config_xml = rules.clone();

    metadata.save(s3lite_host_ports::HostBed::new().ports(), &Ctx::background(), &volume).await.unwrap();

    let bytes = volume.written.lock().unwrap().clone();
    let mut stored = s3lite_bucket_types::BucketMetadata::default();
    stored.unmarshal_msg(&bytes[4..]).unwrap();
    assert_eq!(stored.cors_config_xml, rules, "the rules are read back from the stored document");
}
