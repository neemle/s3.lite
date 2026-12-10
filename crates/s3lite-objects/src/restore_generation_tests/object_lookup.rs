use super::*;
use crate::internal::bucket::replication;
use s3lite_ports::ports::object::{CopySpec, ObjectRef};
use s3lite_time::Timestamp;
use tokio::io::AsyncReadExt;

mod metadata_version_tests;
mod drives_object_tests;
