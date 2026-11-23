use s3lite_xmlio as xml;
use s3lite_bucket_rules::internal::bucket::encryption as sse;
use s3lite_http::internal::http as xhttp;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use s3lite_kernel::domain::kernel::amztime;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_s3client::pkg::tags;
use s3lite_s3select::internal::s3select;

// restoreObjStatus represents a restore-object's status. It can be either
// ongoing or completed.
#[derive(Debug, Clone, Default)]
pub struct RestoreObjStatus {
    pub ongoing: bool,
    pub expiry: Timestamp,
}

impl RestoreObjStatus {
// String returns x-amz-restore compatible representation of r.
    pub fn string(&self) -> String {
        if self.ongoing() {
            return "ongoing-request=\"true\"".to_string();
        }
        format!("ongoing-request=\"false\", expiry-date=\"{}\"", self.expiry.to_http_date())
    }

// Expiry returns expiry of restored object and true if restore-object has completed.
    // Otherwise returns zero value of time.Time and false.
    pub fn expiry(&self) -> (Timestamp, bool) {
        if self.ongoing() {
            return (Timestamp::default(), false);
        }
        (self.expiry, true)
    }

// Ongoing returns true if restore-object is ongoing.
    pub fn ongoing(&self) -> bool {
        self.ongoing
    }

// OnDisk returns true if restored object contents exist in s3.lite. Otherwise returns false.
    // The restore operation could be in one of the following states,
    // - in progress (no content on s3.lite's disks yet)
    // - completed
    // - completed but expired (again, no content on s3.lite's disks)
    pub(crate) fn on_disk(&self) -> bool {
        let (expiry, ok) = self.expiry();
        if ok && Timestamp::now().is_before(expiry) {
            // completed
            return true;
        }
        false// in progress or completed but expired
    }
}
