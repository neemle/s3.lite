//! PORT OF go-src/cmd/batch-replicate.go (184 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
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
    pub NewerThan: xtime::Duration,
    #[serde(rename = "olderThan", default)]
    pub OlderThan: xtime::Duration,
    #[serde(rename = "createdAfter", default)]
    pub CreatedAfter: crate::domain::kernel::gotime::Time,
    #[serde(rename = "createdBefore", default)]
    pub CreatedBefore: crate::domain::kernel::gotime::Time,
    #[serde(rename = "tags", default)]
    pub Tags: Vec<BatchJobKV>,
    #[serde(rename = "metadata", default)]
    pub Metadata: Vec<BatchJobKV>,
}

// BatchJobReplicateFlags various configurations for replication job definition currently includes
// - filter
// - notify
// - retry
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BatchJobReplicateFlags {
    #[serde(rename = "filter", default)]
    pub Filter: BatchReplicateFilter,
    #[serde(rename = "notify", default)]
    pub Notify: BatchJobNotification,
    #[serde(rename = "retry", default)]
    pub Retry: BatchJobRetry,
}

// BatchJobReplicateResourceType defines the type of batch jobs
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchJobReplicateResourceType(pub Cow<'static, str>);

impl BatchJobReplicateResourceType {
    // Validate validates if the replicate resource type is recognized and supported
    pub fn Validate(&self) -> Result<()> {
        if *self == BatchJobReplicateResourceRemote {
        } else if *self == BatchJobReplicateResourceS3 {
        } else {
            return Err(RequestError::InvalidArgument.into());
        }
        Ok(())
    }

    pub fn isSrv(&self) -> bool {
        *self == BatchJobReplicateResourceRemote
    }
}

// Different types of batch jobs..
pub const BatchJobReplicateResourceRemote: BatchJobReplicateResourceType =
    BatchJobReplicateResourceType(Cow::Borrowed("minio"));
pub const BatchJobReplicateResourceS3: BatchJobReplicateResourceType =
    BatchJobReplicateResourceType(Cow::Borrowed("s3"));

// add future targets

// BatchJobReplicateCredentials access credentials for batch replication it may
// be either for target or source.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BatchJobReplicateCredentials {
    #[serde(rename = "accessKey", skip_serializing_if = "String::is_empty", default)] // xml:"AccessKeyId"
    pub AccessKey: String,
    #[serde(rename = "secretKey", skip_serializing_if = "String::is_empty", default)] // xml:"SecretAccessKey"
    pub SecretKey: String,
    #[serde(rename = "sessionToken", skip_serializing_if = "String::is_empty", default)] // xml:"SessionToken"
    pub SessionToken: String,
}

impl BatchJobReplicateCredentials {
    // Empty indicates if credentials are not set
    pub fn Empty(&self) -> bool {
        self.AccessKey == "" && self.SecretKey == "" && self.SessionToken == ""
    }

    // Validate validates if credentials are valid
    pub fn Validate(&self) -> Result<()> {
        if !auth::IsAccessKeyValid(&self.AccessKey) || !auth::IsSecretKeyValid(&self.SecretKey) {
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
    pub Type: BatchJobReplicateResourceType,
    #[serde(rename = "bucket", default)]
    pub Bucket: String,
    #[serde(rename = "prefix", default)]
    pub Prefix: String,
    #[serde(rename = "endpoint", default)]
    pub Endpoint: String,
    #[serde(rename = "path", default)]
    pub Path: String,
    #[serde(rename = "credentials", default)]
    pub Creds: BatchJobReplicateCredentials,
}

impl BatchJobReplicateTarget {
    // ValidPath returns true if path is valid
    pub fn ValidPath(&self) -> bool {
        self.Path == "on" || self.Path == "off" || self.Path == "auto" || self.Path == ""
    }
}

// BatchJobReplicateSource describes source element of the replication job that is
// the source of the data for the target
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BatchJobReplicateSource {
    #[serde(rename = "type", default)]
    pub Type: BatchJobReplicateResourceType,
    #[serde(rename = "bucket", default)]
    pub Bucket: String,
    #[serde(rename = "prefix", default)]
    pub Prefix: BatchJobPrefix,
    #[serde(rename = "endpoint", default)]
    pub Endpoint: String,
    #[serde(rename = "path", default)]
    pub Path: String,
    #[serde(rename = "credentials", default)]
    pub Creds: BatchJobReplicateCredentials,
    #[serde(rename = "snowball", default)]
    pub Snowball: BatchJobSnowball,
}

impl BatchJobReplicateSource {
    // ValidPath returns true if path is valid
    pub fn ValidPath(&self) -> bool {
        match self.Path.as_str() {
            "on" | "off" | "auto" | "" => true,
            _ => false,
        }
    }
}

// BatchJobReplicateV1 v1 of batch job replication
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BatchJobReplicateV1 {
    #[serde(rename = "apiVersion", default)]
    pub APIVersion: String,
    #[serde(rename = "flags", default)]
    pub Flags: BatchJobReplicateFlags,
    #[serde(rename = "target", default)]
    pub Target: BatchJobReplicateTarget,
    #[serde(rename = "source", default)]
    pub Source: BatchJobReplicateSource,

    #[serde(skip)] // msg:"-"
    pub clnt: Option<Arc<s3client::Core>>,
}

impl BatchJobReplicateV1 {
    // RemoteToLocal returns true if source is remote and target is local
    pub fn RemoteToLocal(&self) -> bool {
        !self.Source.Creds.Empty()
    }
}
