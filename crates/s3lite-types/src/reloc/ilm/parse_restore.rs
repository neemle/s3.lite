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
use crate::reloc::ilm::constants::MAX_RESTORE_OBJECT_REQUEST_SIZE;
use crate::reloc::ilm::restore_object_request::RestoreObjectRequest;
use crate::reloc::ilm::restore_obj_status::RestoreObjStatus;
use crate::reloc::ilm::lc_event_src::LcEventSrc;
use crate::reloc::ilm::lc_audit_event::LcAuditEvent;

// parseRestoreRequest parses RestoreObjectRequest from xml
pub fn parse_restore_request(body: &[u8]) -> Result<RestoreObjectRequest> {
    let limit = body.len().min(MAX_RESTORE_OBJECT_REQUEST_SIZE as usize);
    xml::decode_first(&body[..limit])
}

// ongoingRestoreObj constructs restoreObjStatus for an ongoing restore-object.
pub fn ongoing_restore_obj() -> RestoreObjStatus {
    RestoreObjStatus {
        ongoing: true,
        ..Default::default()
    }
}

// completedRestoreObj constructs restoreObjStatus for a completed restore-object with given expiry.
pub fn completed_restore_obj(expiry: Timestamp) -> RestoreObjStatus {
    RestoreObjStatus {
        ongoing: false,
        expiry: expiry,
    }
}

// parseRestoreObjStatus parses restoreHdr from AmzRestore header. If the value is valid it returns a
// restoreObjStatus value with the status and expiry (if any). Otherwise returns
// the empty value and an error indicating the parse failure.
pub fn parse_restore_obj_status(restore_hdr: &str) -> Result<RestoreObjStatus> {
    let tokens = restore_hdr.splitn(2, ',').collect::<Vec<_>>();
    let progress_tokens = tokens[0].splitn(2, '=').collect::<Vec<_>>();
    if progress_tokens.len() != 2 {
        return Err(anyhow!("x-amz-restore header malformed"));
    }
    if progress_tokens[0].trim() != "ongoing-request" {
        return Err(anyhow!("x-amz-restore header malformed"));
    }

    match progress_tokens[1] {
        "true" | "\"true\"" => { // true without double quotes is deprecated in Feb 2022
            if tokens.len() == 1 {
                return Ok(ongoing_restore_obj());
            }
        }
        "false" | "\"false\"" => { // false without double quotes is deprecated in Feb 2022
            return parse_completed_restore(&tokens);
        }
        _ => {}
    }
    Err(anyhow!("x-amz-restore header malformed"))
}

// parseCompletedRestore parses the `expiry-date="..."` part of an `ongoing-request="false"` header.
fn parse_completed_restore(tokens: &[&str]) -> Result<RestoreObjStatus> {
    if tokens.len() != 2 {
        return Err(anyhow!("x-amz-restore header malformed"));
    }
    let expiry_tokens = tokens[1].splitn(2, '=').collect::<Vec<_>>();
    if expiry_tokens.len() != 2 {
        return Err(anyhow!("x-amz-restore header malformed"));
    }
    if expiry_tokens[0].trim() != "expiry-date" {
        return Err(anyhow!("x-amz-restore header malformed"));
    }
    let Ok(expiry) = amztime::parse_header(expiry_tokens[1].trim_matches('"')) else {
        return Err(anyhow!("x-amz-restore header malformed"));
    };
    Ok(completed_restore_obj(expiry))
}

// isRestoredObjectOnDisk returns true if the restored object is on disk. Note
// this function must be called only if object version's transition status is
// complete.
pub fn is_restored_object_on_disk(metadata: &HashMap<String, String>) -> bool {
    let on_disk = false;
    if let Some(restore_hdr) = metadata.get(xhttp::AMZ_RESTORE)
        && let Ok(restore_status) = parse_restore_obj_status(restore_hdr) {
            return restore_status.on_disk();
        }
    on_disk
}

pub fn new_lifecycle_audit_event(src: LcEventSrc, event: lifecycle::Event) -> LcAuditEvent {
    LcAuditEvent {
        event: event,
        source: src,
    }
}
