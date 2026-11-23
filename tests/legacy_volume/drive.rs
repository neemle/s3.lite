use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_time::Timestamp;
use chrono::DateTime;
use serde_json::Value;
use std::path::PathBuf;
use crate::fi_canon::rand_suffix;

pub(super) struct Drive(pub(super) PathBuf);

impl Drive {
pub(super) fn new(tag: &str, format: &str) -> Drive {
        let directory = std::env::temp_dir().join(format!("s3lite-legacy-{}-{}-{}", tag, std::process::id(), rand_suffix()));
        std::fs::create_dir_all(directory.join(".minio.sys").join("multipart").join("bkt").join("obj")).unwrap();
        std::fs::write(directory.join(".minio.sys").join("format.json"), format).unwrap();
        Drive(directory)
    }
}

impl Drop for Drive {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
