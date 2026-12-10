//! Doubles of what the bootstrap reaches through `ServerPorts`: an object layer that makes buckets and hands out a namespace lock,
//! that lock, and an identity store that answers the lookup of an access key and creates service accounts. Each records the
//! calls the bootstrap makes; everything the bootstrap never calls stops the test.
#![allow(unused_variables, clippy::too_many_arguments)]
use crate::domain::auth::auth;
use crate::domain::policy;
use anyhow::{anyhow, Error, Result};
use async_trait::async_trait;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::cmd::object_api_interface::{BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions};
use s3lite_ports::hubs::iam::{CredentialLookup, ServiceAccountAdministration};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::{
    BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs, ListVersionsArgs, ObjectLayer, ObjectRef, PartRef,
    PartsPage, ReadRequest, UploadRef,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_s3client::pkg::tags;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, DataUsageInfo, FileInfo, ListMultipartsInfo, ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo,
    MultipartInfo, NewMultipartUploadResult, ObjectInfo, PartInfo, StorageInfo,
};
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::iam::{NewServiceAccountOpts, UpdateServiceAccountOpts, UserIdentity};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[path = "server_doubles_tests/object_layer_doubles.rs"]
mod object_layer_doubles;
#[path = "server_doubles_tests/identity_double.rs"]
mod identity_double;
pub(super) use object_layer_doubles::*;
pub(super) use identity_double::*;
