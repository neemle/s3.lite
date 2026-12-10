use super::*;
use s3lite_ports::ports::object::{CopySpec, ObjectRef};
use crate::restore_generation_tests::object_upload::hello_body;
use tokio::io::AsyncReadExt;

mod metadata_version_tests;
mod metadata_drives_tests;
mod listing_copies_tests;
