use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, request_with_metadata};
use crate::s3::Adapter;
use http::{HeaderMap, Method};
use s3lite_ports::cmd::{RemoteVersionID, WarmBackendGetOpts};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{decrypt_object_meta_with, new_bucket_sse_config_sys, new_tier_config_mgr};
use s3lite_services::internal::kms;
use s3lite_services::pkg::policy;
use s3lite_services::sio;
use s3lite_types::cmd::BucketInfo;
use s3s::S3;
use s3s::dto::{
    CSVInput, CSVOutput, Encryption, ExpressionType, FileHeaderInfo, InputSerialization, MetadataEntry, OutputLocation,
    OutputSerialization, RestoreRequestType, S3Location, SelectParameters, ServerSideEncryption, StorageClass, Tag,
    Tagging,
};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::time::Duration;
use tokio::io::AsyncRead;

mod select_restore_failures;
mod select_restore_output;
use select_restore_failures::*;
