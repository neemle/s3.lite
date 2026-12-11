use super::*;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, headers, request_with_notifier,
};
use crate::s3::Adapter;
use http::Method;
use s3lite_types::cmd::{InsufficientReadQuorum, InsufficientWriteQuorum, ObjectNotFound, VersionNotFound};
use s3s::dto::{GetObjectTaggingInput, Tag};
use s3s::{S3, S3ErrorCode};

mod tagging_reads_and_writes;
mod tagging_denials;
use tagging_reads_and_writes::*;
