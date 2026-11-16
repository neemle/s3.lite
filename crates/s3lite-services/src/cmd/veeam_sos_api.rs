//! PORT OF go-src/cmd/veeam-sos-api.go (218 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

// Copyright (c) 2015-2023 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// "bytes", "context", "encoding/xml", "io", "os", "strings"
// "internal/logger"
use crate::internal::logger;

fn is_zero_int(v: &i32) -> bool {
    *v == 0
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
pub struct apiEndpoints {
    #[serde(rename = "IAMEndpoint")]
    pub IAMEndpoint: String,
    #[serde(rename = "STSEndpoint")]
    pub STSEndpoint: String,
}

// globalVeeamForceSC is set by the environment variable _MINIO_VEEAM_FORCE_SC
// This will override the storage class returned by the storage backend if it is non-standard
// and we detect a Veeam client by checking the User Agent.
pub static globalVeeamForceSC: LazyLock<String> = LazyLock::new(|| std::env::var("_MINIO_VEEAM_FORCE_SC").unwrap_or_default());

// anonymous struct in systemInfo.ProtocolCapabilities
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct systemInfoProtocolCapabilities {
    #[serde(rename = "CapacityInfo")]
    pub CapacityInfo: bool,
    #[serde(rename = "UploadSessions")]
    pub UploadSessions: bool,
    #[serde(rename = "IAMSTS")]
    pub IAMSTS: bool,
}

// anonymous struct in systemInfo.SystemRecommendations
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct systemInfoSystemRecommendations {
    #[serde(rename = "S3ConcurrentTaskLimit", skip_serializing_if = "is_zero_int")]
    pub S3ConcurrentTaskLimit: i32,
    #[serde(rename = "S3MultiObjectDeleteLimit", skip_serializing_if = "is_zero_int")]
    pub S3MultiObjectDeleteLimit: i32,
    #[serde(rename = "StorageCurrentTaskLimit", skip_serializing_if = "is_zero_int")]
    pub StorageCurrentTaskLimit: i32,
    #[serde(rename = "KbBlockSize")]
    pub KBBlockSize: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "SystemInfo")]
pub struct systemInfo {
    #[serde(skip)]
    pub XMLName: String, // xml:"SystemInfo" json:"-"
    #[serde(rename = "ProtocolVersion")]
    pub ProtocolVersion: String,
    #[serde(rename = "ModelName")]
    pub ModelName: String,
    #[serde(rename = "ProtocolCapabilities")] // sic: tagged `mxl:` in the Go source
    pub ProtocolCapabilities: systemInfoProtocolCapabilities,
    #[serde(rename = "APIEndpoints", skip_serializing_if = "Option::is_none")]
    pub APIEndpoints: Option<apiEndpoints>,
    #[serde(rename = "SystemRecommendations")]
    pub SystemRecommendations: systemInfoSystemRecommendations,
}

// This optional functionality allows vendors to report space information to Veeam products, and Veeam will make placement
// decisions based on this information. For example, Veeam Backup & Replication has a Scale-out-Backup-Repository feature where
// multiple buckets can be used together. The placement logic for additional backup files is based on available space. Other values
// will augment the Veeam user interface and statistics, including free space warnings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "CapacityInfo")]
pub struct capacityInfo {
    #[serde(skip)]
    pub XMLName: String, // xml:"CapacityInfo" json:"-"
    #[serde(rename = "Capacity")]
    pub Capacity: i64,
    #[serde(rename = "Available")]
    pub Available: i64,
    #[serde(rename = "Used")]
    pub Used: i64,
}

pub const systemXMLObject: &str = ".system-d26a9498-cb7c-4a87-a44a-8ae204f5ba6c/system.xml";
pub const capacityXMLObject: &str = ".system-d26a9498-cb7c-4a87-a44a-8ae204f5ba6c/capacity.xml";
pub const veeamAgentSubstr: &str = "APN/1.0 Veeam/1.0";

pub fn isVeeamSOSAPIObject(object: &str) -> bool {
    match object {
        systemXMLObject | capacityXMLObject => true,
        _ => false,
    }
}

// isVeeamClient - returns true if the request is from Veeam client.
pub fn isVeeamClient(ctx: &Ctx) -> bool {
    let ri = logger::GetReqInfo(ctx);
    ri.is_some() && ri.unwrap().UserAgent.contains(veeamAgentSubstr)
}

pub async fn veeamSOSAPIHeadObject(ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
    match veeamSOSAPIGetObject(ctx, bucket, object, None, opts).await {
        Ok(mut gr) => {
            let _ = gr.Close(); // Go ignores the returned error
            Ok(gr.ObjInfo.clone())
        }
        Err(err) => Err(err),
    }
}

pub async fn veeamSOSAPIGetObject(ctx: &Ctx, bucket: &str, object: &str, rs: Option<&HTTPRangeSpec>, opts: ObjectOptions) -> Result<GetObjectReader> {
    let buf: Vec<u8>;
    match object {
        systemXMLObject => {
            let mut si = systemInfo {
                ProtocolVersion: "\"1.0\"".to_string(),
                ModelName: "\"s3.lite ".to_string() + ReleaseTag + "\"",
                ..Default::default()
            };
            si.ProtocolCapabilities.CapacityInfo = true;

            // Default recommended block size with s3.lite.
            si.SystemRecommendations.KBBlockSize = 4096;

            buf = encodeResponse(&si);
        }
        capacityXMLObject => {
            let objAPI = newObjectLayerFn();
            if objAPI.is_none() {
                return Err(anyhow::Error::new(PeerError::ServerNotInitialized));
            }
            let objAPI = objAPI.unwrap();

            let q = app().buckets.bucket_quota_sys.Get(ctx, bucket).await.unwrap_or(None);
            let binfo = app().buckets.bucket_quota_sys.GetBucketUsageInfo(ctx, bucket).await;

            let mut ci = capacityInfo {
                Used: binfo.Size as i64,
                ..Default::default()
            };

            let quotaSize = getBucketQuotaSize(q.as_deref()) as i64;

            if quotaSize == 0 {
                let mut info = objAPI.StorageInfo(ctx, true).await;
                info.Backend = objAPI.BackendInfo();

                ci.Capacity = GetTotalUsableCapacity(&info.Disks, &info) as i64;
            } else {
                ci.Capacity = quotaSize;
            }
            ci.Available = ci.Capacity - ci.Used;

            buf = encodeResponse(&ci);
        }
        _ => {
            return Err(anyhow::Error::new(StorageError::FileNotFound));
        }
    }

    let etag = getMD5Hash(&buf);
    let mut r = std::io::Cursor::new(buf);
    let rSize = r.get_ref().len() as i64;

    let (mut off, mut length) = (0i64, rSize);
    if let Some(rs) = rs {
        let (o, l) = Some(rs.clone()).GetOffsetLength(rSize)?;
        off = o;
        length = l;
    }
    let _ = std::io::Seek::seek(&mut r, std::io::SeekFrom::Start(off as u64)); // r.Seek(off, io.SeekStart)

    NewGetObjectReaderFromReader(
        Box::new(tokio::io::AsyncReadExt::take(r, length as u64)), // io.LimitReader(r, length)
        ObjectInfo {
            Bucket: bucket.to_string(),
            Name: object.to_string(),
            Size: rSize,
            IsLatest: true,
            ContentType: mimeXML.to_string(),
            NumVersions: 1,
            ETag: etag,
            ModTime: UTCNow(),
            ..Default::default()
        },
        &opts,
        Vec::new(),
    )
    .await
}
