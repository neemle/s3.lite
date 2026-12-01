use super::*;
use crate::admin_types;
use crate::cmd::AppState;
use crate::cmd::memory_objects_tests::MemoryObjects;
use s3lite_bucket_types::BucketQuotaQueries;
use s3lite_types::cmd::BucketUsageInfo;
use std::sync::Arc;
use tokio::io::AsyncReadExt;

struct Quota(Option<u64>);
s3lite_host_ports::impl_hub_any!(Quota);

#[async_trait::async_trait]
impl BucketQuotaQueries for Quota {
    async fn get_value(&self, _: &Ctx, bucket: &str) -> Result<Option<Arc<admin_types::BucketQuota>>> {
        assert_eq!(bucket, "records");
        Ok(self.0.map(|size| {
            Arc::new(admin_types::BucketQuota {
                size,
                type_: admin_types::HARD_QUOTA,
                ..Default::default()
            })
        }))
    }

    async fn get_bucket_usage_info(&self, _: &Ctx, bucket: &str) -> BucketUsageInfo {
        assert_eq!(bucket, "records");
        BucketUsageInfo {
            size: 80,
            ..Default::default()
        }
    }

    async fn enforce_quota_hard(&self, _: &Ctx, _: &str, _: i64) -> Result<()> {
        unreachable!("SOS capacity reports are reads")
    }
}

#[tokio::test]
async fn veeam_capacity_uses_the_hard_quota_or_the_capacity_of_the_data_drives() {
    let app = AppState::new();
    let mut store = MemoryObjects::new("records");
    store.storage.backend.standard_sc_data = vec![2];
    store.storage.disks = (0..4)
        .map(|disk_index| admin_types::Disk {
            pool_index: 0,
            disk_index,
            total_space: 1_024,
            ..Default::default()
        })
        .collect();
    let host = VeeamHost {
        buckets: &app.buckets,
        api: &store,
    };
    let object = ObjRef {
        bucket: "records",
        object: CAPACITY_XML_OBJECT,
    };
    for (quota, expected) in [(Some(700), 700), (None, 2_048)] {
        *app.buckets.bucket_quota_sys.write() = Some(Arc::new(Quota(quota)));
        let mut reader = veeam_sosapi_get_object(host, &Ctx::background(), object, None, ObjectOptions::default())
            .await
            .unwrap();
        let mut xml = String::new();
        reader.reader.read_to_string(&mut xml).await.unwrap();
        let capacity: CapacityInfo = quick_xml::de::from_str(&xml).unwrap();
        assert_eq!(capacity.capacity, expected);
        assert_eq!(capacity.used, 80);
        assert_eq!(capacity.available, expected - 80);
    }
}

#[tokio::test]
async fn the_veeam_system_document_supports_a_range_and_a_matching_head() {
    let app = AppState::new();
    let store = MemoryObjects::new("records");
    let host = VeeamHost {
        buckets: &app.buckets,
        api: &store,
    };
    let object = ObjRef {
        bucket: "records",
        object: SYSTEM_XML_OBJECT,
    };
    let ctx = Ctx::background();
    let mut full = veeam_sosapi_get_object(host, &ctx, object, None, ObjectOptions::default())
        .await
        .unwrap();
    let mut bytes = Vec::new();
    full.reader.read_to_end(&mut bytes).await.unwrap();
    let xml = std::str::from_utf8(&bytes).unwrap();
    assert!(xml.contains("<CapacityInfo>true</CapacityInfo>"));
    assert!(xml.contains("<KbBlockSize>4096</KbBlockSize>"));
    assert!(xml.contains("s3.lite"));

    let range = HTTPRangeSpec {
        start: 3,
        end: 8,
        ..Default::default()
    };
    let mut partial = veeam_sosapi_get_object(host, &ctx, object, Some(&range), ObjectOptions::default())
        .await
        .unwrap();
    let mut data = Vec::new();
    partial.reader.read_to_end(&mut data).await.unwrap();
    assert_eq!(data, bytes[3..=8]);
    let head = veeam_sosapi_head_object(host, &ctx, object, ObjectOptions::default())
        .await
        .unwrap();
    assert_eq!(head.size, bytes.len() as i64);
    assert_eq!(head.content_type, MIME_XML);
    assert_eq!(head.e_tag, partial.obj_info.e_tag);

    let outside = HTTPRangeSpec { start: bytes.len() as i64, end: bytes.len() as i64 + 8, ..Default::default() };
    let error = veeam_sosapi_get_object(host, &ctx, object, Some(&outside), ObjectOptions::default()).await.err().unwrap();
    assert!(s3lite_errkit::find::<_, s3lite_types::cmd::InvalidRange>(&error).is_some(), "{error}");

    let unrelated = ObjRef {
        bucket: "records",
        object: "ordinary.xml",
    };
    let error = veeam_sosapi_head_object(host, &ctx, unrelated, ObjectOptions::default())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound));
    assert!(is_veeam_sosapi_object(object.object));
    assert!(!is_veeam_sosapi_object(unrelated.object));
}

#[test]
fn the_veeam_user_agent_is_detected_from_the_request_information() {
    let ctx = Ctx::background();
    assert!(!is_veeam_client(&ctx));
    let request = logger::ReqInfo {
        user_agent: "APN/1.0 Veeam/1.0 backup".into(),
        ..Default::default()
    };
    let ctx = logger::set_req_info(&ctx, Arc::new(request));
    assert!(is_veeam_client(&ctx));
}
