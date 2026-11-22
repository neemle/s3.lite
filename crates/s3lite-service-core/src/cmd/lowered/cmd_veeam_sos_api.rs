//! Items lowered out of `cmd/veeam_sos_api` so that the crates form a DAG (services split, phase A).

use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_ports::ports::object::ObjectLayer;
use crate::cmd::BucketsState;
use serde::Deserialize;
use s3lite_types::reloc::readers::GetObjectReader;
use s3lite_types::cmd::HTTPRangeSpec;
use s3lite_types::reloc::api_shapes::MIME_XML;
use crate::cmd::ObjRef;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use crate::cmd::RELEASE_TAG;
use anyhow::Result;
use serde::Serialize;
use s3lite_types::cmd::StorageError;
use crate::cmd::encode_response;
use crate::cmd::get_bucket_quota_size;
use s3lite_types::domain::types::get_md5_hash;
use crate::cmd::get_total_usable_capacity;
use crate::cmd::new_get_object_reader_from_reader;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_ctx::Ctx;
// "bytes", "context", "encoding/xml", "io", "os", "strings"
// "internal/logger"
use crate::internal::logger;

pub(crate) fn is_zero_int(value: &i32) -> bool {
    *value == 0
}

// From Veeam-SOSAPI_1.0_Document_v1.02d.pdf
// - SOSAPI Protocol Version
// - Model Name of the vendor plus version for statistical analysis.
// - List of Smart Object Storage protocol capabilities supported by the server.
// Currently, there are three capabilities supported:
//   - Capacity Reporting
//   - Backup data locality for upload sessions (Veeam Smart Entity)
//   - Handover of IAM & STS Endpoints instead of manual definition in Veeam Backup & Replication. This allows Veeam
//     Agents to directly backup to object storage.
//
// An object storage system can implement one, multiple, or all functions.
//
//   - Optional (mandatory if <IAMSTS> is true): Set Endpoints for IAM and STS processing.
//
//   - Optional: Set server preferences for Backup & Replication parallel sessions, batch size of deletes, and block sizes (before
//     compression). This is an optional area; by default, there should be no <SystemRecommendations> section in the
//     system.xml. Vendors can work with Veeam Product Management and the Alliances team on getting approval to integrate
//     specific system recommendations based on current support case statistics and storage performance possibilities.
//     Vendors might change the settings based on the configuration and scale out of the solution (more storage nodes =>
//     higher task limit).
//
//     <S3ConcurrentTaskLimit>
//
//   - Defines how many S3 operations are executed parallel within one Repository Task Slot (and within one backup object
//     that gets offloaded). The same registry key setting overwrites the storage-defined setting.
//     Optional value, default 64, range: 1-unlimited
//
//   - <S3MultiObjectDeleteLimit>
//     Some of the Veeam products use Multi Delete operations. This setting can reduce how many objects are included in one
//     multi-delete operation. The same registry key setting overwrites the storage-defined setting.
//     Optional value, default 1000, range: 1-unlimited (S3 standard maximum is 1000 and should not be set higher)
//
//   - <StorageConcurrentTasksLimit>
//     Setting reduces the parallel Repository Task slots that offload or write data to object storage. The same user interface
//     setting overwrites the storage-defined setting.
//     Optional value, default 0, range: 0-unlimited (0 equals unlimited, which means the maximum configured repository task
//     slots are used for object offloading or writing)
//
//   - <KbBlockSize>
//     Veeam Block Size for backup and restore processing before compression is applied. The higher the block size, the more
//     backup space is needed for incremental backups. Larger block sizes also mean less performance for random read restore
//     methods like Instant Restore, File Level Recovery, and Database/Application restores. Veeam recommends that vendors
//     optimize the storage system for the default value of 1MB minus compression object sizes. The setting simultaneously
//     affects read from source, block, file, dedup, and object storage backup targets for a specific Veeam Job. When customers
//     create a new backup job and select the object storage or a SOBR as a backup target with this setting, the job default
//     setting will be set to this value. This setting will be only applied to newly created jobs (manual changes with Active Full
//     processing possible from the customer side).
//     Optional value, default 1024, allowed values 256,512,1024,4096,8192, value defined in KB size.
//
// - The object should be present in all buckets accessed by Veeam products that want to leverage the SOSAPI functionality.
//
// - The current protocol version is 1.0.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "apiEndpoints")]
pub(crate) struct ApiEndpoints {
    #[serde(rename = "IAMEndpoint")]
    pub iam_endpoint: String,
    #[serde(rename = "STSEndpoint")]
    pub sts_endpoint: String,
}

// globalVeeamForceSC (now `LifeState::veeam_force_sc`) is set by the environment variable _S3LITE_VEEAM_FORCE_SC
// anonymous struct in systemInfo.ProtocolCapabilities
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "systemInfoProtocolCapabilities")]
pub(crate) struct SystemInfoProtocolCapabilities {
    #[serde(rename = "CapacityInfo")]
    pub capacity_info: bool,
    #[serde(rename = "UploadSessions")]
    pub upload_sessions: bool,
    #[serde(rename = "IAMSTS")]
    pub iamsts: bool,
}

// anonymous struct in systemInfo.SystemRecommendations
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "systemInfoSystemRecommendations")]
pub(crate) struct SystemInfoSystemRecommendations {
    #[serde(rename = "S3ConcurrentTaskLimit", skip_serializing_if = "is_zero_int")]
    pub s3_concurrent_task_limit: i32,
    #[serde(rename = "S3MultiObjectDeleteLimit", skip_serializing_if = "is_zero_int")]
    pub s3_multi_object_delete_limit: i32,
    #[serde(rename = "StorageCurrentTaskLimit", skip_serializing_if = "is_zero_int")]
    pub storage_current_task_limit: i32,
    #[serde(rename = "KbBlockSize")]
    pub kb_block_size: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "SystemInfo")]
pub(crate) struct SystemInfo {
    #[serde(rename = "ProtocolVersion")]
    pub protocol_version: String,
    #[serde(rename = "ModelName")]
    pub model_name: String,
    #[serde(rename = "ProtocolCapabilities")] // sic: tagged `mxl:` in the Go source
    pub protocol_capabilities: SystemInfoProtocolCapabilities,
    #[serde(rename = "APIEndpoints", skip_serializing_if = "Option::is_none")]
    pub api_endpoints: Option<ApiEndpoints>,
    #[serde(rename = "SystemRecommendations")]
    pub system_recommendations: SystemInfoSystemRecommendations,
}

// This optional functionality allows vendors to report space information to Veeam products, and Veeam will make placement
// decisions based on this information. For example, Veeam Backup & Replication has a Scale-out-Backup-Repository feature where
// multiple buckets can be used together. The placement logic for additional backup files is based on available space. Other values
// will augment the Veeam user interface and statistics, including free space warnings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "CapacityInfo")]
pub(crate) struct CapacityInfo {
    #[serde(rename = "Capacity")]
    pub capacity: i64,
    #[serde(rename = "Available")]
    pub available: i64,
    #[serde(rename = "Used")]
    pub used: i64,
}

pub(crate) const SYSTEM_XML_OBJECT: &str = ".system-d26a9498-cb7c-4a87-a44a-8ae204f5ba6c/system.xml";

pub(crate) const CAPACITY_XML_OBJECT: &str = ".system-d26a9498-cb7c-4a87-a44a-8ae204f5ba6c/capacity.xml";

pub(crate) const VEEAM_AGENT_SUBSTR: &str = "APN/1.0 Veeam/1.0";

pub(crate) fn is_veeam_sosapi_object(object: &str) -> bool {
    matches!(object, SYSTEM_XML_OBJECT | CAPACITY_XML_OBJECT)
}

// isVeeamClient - returns true if the request is from Veeam client.
pub(crate) fn is_veeam_client(ctx: &Ctx) -> bool {
    logger::get_req_info(ctx).is_some_and(|ri| ri.user_agent.contains(VEEAM_AGENT_SUBSTR))
}

/// What the SOS API answers read: the quota system of the bucket state and the object layer the capacity comes from.
#[derive(Clone, Copy)]
pub(crate) struct VeeamHost<'a> {
    pub buckets: &'a BucketsState,
    pub api: &'a dyn ObjectLayer,
}

pub(crate) async fn veeam_sosapi_head_object(host: VeeamHost<'_>, ctx: &Ctx, object: ObjRef<'_>, options: ObjectOptions) -> Result<ObjectInfo> {
    match veeam_sosapi_get_object(host, ctx, object, None, options).await {
        Ok(mut gr) => {
            let _ = gr.close(); // Go ignores the returned error
            Ok(gr.obj_info.clone())
        }
        Err(error) => Err(error),
    }
}

/// The system.xml answer: the protocol the server speaks and what it recommends.
pub(crate) fn system_info_response() -> Vec<u8> {
    let mut system_info = SystemInfo {
        protocol_version: "\"1.0\"".to_string(),
        model_name: "\"s3.lite ".to_string() + RELEASE_TAG + "\"",
        ..Default::default()
    };
    system_info.protocol_capabilities.capacity_info = true;

    // Default recommended block size with s3.lite.
    system_info.system_recommendations.kb_block_size = 4096;

    encode_response(&system_info)
}

/// The capacity.xml answer: the capacity of the bucket (its quota, else what the drives can hold) and what is used.
pub(crate) async fn capacity_info_response(host: VeeamHost<'_>, ctx: &Ctx, bucket: &str) -> Vec<u8> {
    let quota = host.buckets.bucket_quota_sys.get_value(ctx, bucket).await.unwrap_or(None);
    let usage = host.buckets.bucket_quota_sys.get_bucket_usage_info(ctx, bucket).await;

    let mut capacity_info = CapacityInfo { used: usage.size as i64, ..Default::default() };

    let quota_size = get_bucket_quota_size(quota.as_deref()) as i64;

    if quota_size == 0 {
        let mut info = host.api.storage_info(ctx, true).await;
        info.backend = host.api.backend_info();

        capacity_info.capacity = get_total_usable_capacity(&info.disks, &info) as i64;
    } else {
        capacity_info.capacity = quota_size;
    }
    capacity_info.available = capacity_info.capacity - capacity_info.used;

    encode_response(&capacity_info)
}

pub(crate) async fn veeam_sosapi_get_object(host: VeeamHost<'_>, ctx: &Ctx, obj: ObjRef<'_>, range: Option<&HTTPRangeSpec>, options: ObjectOptions) -> Result<GetObjectReader> {
    let ObjRef { bucket, object } = obj;
    let buffer: Vec<u8> = match object {
        SYSTEM_XML_OBJECT => system_info_response(),
        CAPACITY_XML_OBJECT => capacity_info_response(host, ctx, bucket).await,
        _ => {
            return Err(anyhow::Error::new(StorageError::FileNotFound));
        }
    };

    xml_object_reader(bucket, object, buffer, range, &options).await
}

/// The reader of the (range of the) generated document of a SOS API object.
pub(crate) async fn xml_object_reader(bucket: &str, object: &str, buffer: Vec<u8>, range: Option<&HTTPRangeSpec>, options: &ObjectOptions) -> Result<GetObjectReader> {
    let etag = get_md5_hash(&buffer);
    let mut reader = std::io::Cursor::new(buffer);
    let reader_size = reader.get_ref().len() as i64;

    let (mut offset, mut length) = (0i64, reader_size);
    if let Some(range) = range {
        (offset, length) = Some(range.clone()).get_offset_length(reader_size)?;
    }
    let _ = std::io::Seek::seek(&mut reader, std::io::SeekFrom::Start(offset as u64)); // r.Seek(off, io.SeekStart)

    new_get_object_reader_from_reader(
        Box::new(tokio::io::AsyncReadExt::take(reader, length as u64)), // io.LimitReader(r, length)
        ObjectInfo {
            bucket: bucket.to_string(),
            name: object.to_string(),
            size: reader_size,
            is_latest: true,
            content_type: MIME_XML.to_string(),
            num_versions: 1,
            e_tag: etag,
            mod_time: utc_now(),
            ..Default::default()
        },
        options,
        Vec::new(),
    )
    .await
}
