//! Adapter core: a handle on the object layer port plus error/entry mapping shared by the layer_* files.
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use crate::console::backend::{BackendError, BucketEntry, ObjectEntry};
use crate::cmd::{toAPIError, BucketInfo, ObjectInfo};
use crate::vendor::*;
use crate::ports::object::ObjectLayer;
use chrono::SecondsFormat;
use std::sync::Arc;

/// Layer drives the `ObjectLayer` port for one console request.
pub struct Layer {
    pub obj: Arc<dyn ObjectLayer>,
    pub ctx: Ctx,
}

impl Layer {
    /// err maps an object-layer error to the HTTP status and message of the S3 API.
    pub fn err(&self, e: &anyhow::Error) -> BackendError {
        let api = toAPIError(&self.ctx, e);
        BackendError {
            status: api.HTTPStatusCode.clamp(400, 599) as u16,
            message: api.Description.clone(),
            detail: format!("{}: {}", api.Code, api.Description),
        }
    }
}

fn rfc3339(t: &Timestamp) -> String {
    if t.timestamp() <= 0 {
        return String::new();
    }
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub fn bucket_entry(b: &BucketInfo) -> BucketEntry {
    BucketEntry { name: b.Name.clone(), created: rfc3339(&b.Created), versioning: b.Versioning, locking: b.ObjectLocking }
}

/// display_size is the size the client sees (the logical size for transformed objects).
pub fn display_size(o: &ObjectInfo) -> i64 {
    match o.ActualSize {
        Some(n) if n >= 0 => n,
        _ => o.Size,
    }
}

pub fn object_entry(o: &ObjectInfo) -> ObjectEntry {
    ObjectEntry {
        name: o.Name.clone(),
        size: display_size(o),
        last_modified: rfc3339(&o.ModTime),
        etag: o.ETag.trim_matches('"').to_string(),
        content_type: o.ContentType.clone(),
        version_id: o.VersionID.clone(),
        is_latest: o.IsLatest,
        is_delete_marker: o.DeleteMarker,
    }
}

/// prefix_entry is a common prefix ("folder") row.
pub fn prefix_entry(prefix: &str) -> ObjectEntry {
    ObjectEntry { name: prefix.to_string(), is_latest: true, ..Default::default() }
}
