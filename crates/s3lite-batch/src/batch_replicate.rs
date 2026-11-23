//! PORT OF go-src/cmd/batch-replicate.go (184 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::batch_handlers::BatchJobPrefix;
use s3lite_service_core::cmd::hub_ports::TierLookup;
use s3lite_types::domain::types::batch_job_common_types::{
    BatchJobKV, BatchJobNotification, BatchJobRetry, BatchJobSnowball,
};
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_xl_storage::cmd::rename;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_service_core::prelude::Result;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::borrow::Cow;
use crate::s3_client as s3client;
use crate::internal::auth;
use crate::pkg::xtime;

//go:generate msgp -file $GOFILE

// replicate:
//   # source of the objects to be replicated
//   source:
//     type: "minio"
//     bucket: "testbucket"
//     prefix: "spark/"
//
//   # optional flags based filtering criteria
//   # for source objects
//   flags:
//     filter:
//       newerThan: "7d"
//       olderThan: "7d"
//       createdAfter: "date"
//       createdBefore: "date"
//       tags:
//         - key: "name"
//           value: "value*"
//       metadata:
//         - key: "content-type"
//           value: "image/*"
//     notify:
//       endpoint: "https://splunk-hec.dev.com"
//       token: "Splunk ..." # e.g. "Bearer token"
//
//   # target where the objects must be replicated
//   target:
//     type: "minio"
//     bucket: "testbucket1"
//     endpoint: "https://play.min.io"
//     path: "on"
//     credentials:
//       accessKey: "minioadmin"
//       secretKey: "minioadmin"
//       sessionToken: ""

// BatchReplicateFilter holds all the filters currently supported for batch replication
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BatchReplicateFilter {
    #[serde(rename = "newerThan", default)]
    pub newer_than: xtime::Duration,
    #[serde(rename = "olderThan", default)]
    pub older_than: xtime::Duration,
    #[serde(rename = "createdAfter", default)]
    pub created_after: Timestamp,
    #[serde(rename = "createdBefore", default)]
    pub created_before: Timestamp,
    #[serde(rename = "tags", default)]
    pub tags: Vec<BatchJobKV>,
    #[serde(rename = "metadata", default)]
    pub metadata: Vec<BatchJobKV>,
}

// BatchJobReplicateFlags various configurations for replication job definition currently includes
// - filter
// - notify
// - retry
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BatchJobReplicateFlags {
    #[serde(rename = "filter", default)]
    pub filter: BatchReplicateFilter,
    #[serde(rename = "notify", default)]
    pub notify: BatchJobNotification,
    #[serde(rename = "retry", default)]
    pub retry: BatchJobRetry,
}

// BatchJobReplicateResourceType defines the type of batch jobs
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchJobReplicateResourceType(pub Cow<'static, str>);

impl BatchJobReplicateResourceType {
    // Validate validates if the replicate resource type is recognized and supported
    pub fn ensure_valid(&self) -> Result<()> {
        if *self == BATCH_JOB_REPLICATE_RESOURCE_REMOTE {
        } else if *self == BATCH_JOB_REPLICATE_RESOURCE_S3 {
        } else {
            return Err(RequestError::InvalidArgument.into());
        }
        Ok(())
    }

    pub fn is_srv(&self) -> bool {
        *self == BATCH_JOB_REPLICATE_RESOURCE_REMOTE
    }
}

// Different types of batch jobs..
pub const BATCH_JOB_REPLICATE_RESOURCE_REMOTE: BatchJobReplicateResourceType =
    BatchJobReplicateResourceType(Cow::Borrowed("minio"));
pub const BATCH_JOB_REPLICATE_RESOURCE_S3: BatchJobReplicateResourceType =
    BatchJobReplicateResourceType(Cow::Borrowed("s3"));

// add future targets

// BatchJobReplicateCredentials access credentials for batch replication it may
// be either for target or source.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BatchJobReplicateCredentials {
    #[serde(rename = "accessKey", skip_serializing_if = "String::is_empty", default)] // xml:"AccessKeyId"
    pub access_key: String,
    #[serde(rename = "secretKey", skip_serializing_if = "String::is_empty", default)] // xml:"SecretAccessKey"
    pub secret_key: String,
    #[serde(rename = "sessionToken", skip_serializing_if = "String::is_empty", default)] // xml:"SessionToken"
    pub session_token: String,
}

impl BatchJobReplicateCredentials {
    // Empty indicates if credentials are not set
    pub fn empty(&self) -> bool {
        self.access_key.is_empty() && self.secret_key.is_empty() && self.session_token.is_empty()
    }

    // Validate validates if credentials are valid
    pub fn ensure_valid(&self) -> Result<()> {
        if !auth::is_access_key_valid(&self.access_key) || !auth::is_secret_key_valid(&self.secret_key) {
            return Err(RequestError::InvalidArgument.into());
        }
        Ok(())
    }
}

// BatchJobReplicateTarget describes target element of the replication job that receives
// the filtered data from source
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BatchJobReplicateTarget {
    #[serde(rename = "type", default)]
    pub type_: BatchJobReplicateResourceType,
    #[serde(rename = "bucket", default)]
    pub bucket: String,
    #[serde(rename = "prefix", default)]
    pub prefix: String,
    #[serde(rename = "endpoint", default)]
    pub endpoint: String,
    #[serde(rename = "path", default)]
    pub path: String,
    #[serde(rename = "credentials", default)]
    pub creds: BatchJobReplicateCredentials,
}

impl BatchJobReplicateTarget {
    // ValidPath returns true if path is valid
    pub fn valid_path(&self) -> bool {
        self.path == "on" || self.path == "off" || self.path == "auto" || self.path.is_empty()
    }
}

// BatchJobReplicateSource describes source element of the replication job that is
// the source of the data for the target
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BatchJobReplicateSource {
    #[serde(rename = "type", default)]
    pub type_: BatchJobReplicateResourceType,
    #[serde(rename = "bucket", default)]
    pub bucket: String,
    #[serde(rename = "prefix", default)]
    pub prefix: BatchJobPrefix,
    #[serde(rename = "endpoint", default)]
    pub endpoint: String,
    #[serde(rename = "path", default)]
    pub path: String,
    #[serde(rename = "credentials", default)]
    pub creds: BatchJobReplicateCredentials,
    #[serde(rename = "snowball", default)]
    pub snowball: BatchJobSnowball,
}

impl BatchJobReplicateSource {
    // ValidPath returns true if path is valid
    pub fn valid_path(&self) -> bool {
        matches!(self.path.as_str(), "on" | "off" | "auto" | "")
    }
}

// BatchJobReplicateV1 v1 of batch job replication
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BatchJobReplicateV1 {
    #[serde(rename = "apiVersion", default)]
    pub api_version: String,
    #[serde(rename = "flags", default)]
    pub flags: BatchJobReplicateFlags,
    #[serde(rename = "target", default)]
    pub target: BatchJobReplicateTarget,
    #[serde(rename = "source", default)]
    pub source: BatchJobReplicateSource,

    #[serde(skip)] // msg:"-"
    pub clnt: Option<Arc<s3client::Core>>,
}

impl BatchJobReplicateV1 {
    // RemoteToLocal returns true if source is remote and target is local
    pub fn remote_to_local(&self) -> bool {
        !self.source.creds.empty()
    }
}
