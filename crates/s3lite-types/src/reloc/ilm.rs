//! Relocation step: see `reloc/mod.rs`.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use s3lite_xmlio as xml;
use s3lite_kernel::domain::kernel::amztime;
use s3lite_bucket_rules::internal::bucket::{encryption as sse, lifecycle};
use s3lite_http::internal::http as xhttp;
use s3lite_s3client::pkg::tags;
use s3lite_s3select::internal::s3select;

// TransitionStatus status of transition
pub const TRANSITION_STATUS: &str = "transition-status";

// TransitionedObjectName name of transitioned object
pub const TRANSITIONED_OBJECT_NAME: &str = "transitioned-object";

// TransitionedVersionID is version of remote object
pub const TRANSITIONED_VERSION_ID: &str = "transitioned-versionID";

// TransitionTier name of transition storage class
pub const TRANSITION_TIER: &str = "transition-tier";

// RestoreRequestType represents type of restore.
pub type RestoreRequestType = String;

// SelectRestoreRequest specifies select request. This is the only valid value
pub const SELECT_RESTORE_REQUEST: &str = "SELECT";

// Encryption specifies encryption setting on restored bucket
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Encryption {
    #[serde(rename = "EncryptionType", default)]
    pub encryption_type: sse::Algorithm,
    #[serde(rename = "KMSContext", default, skip_serializing_if = "String::is_empty")]
    pub kms_context: String,
    #[serde(rename = "KMSKeyId", default, skip_serializing_if = "String::is_empty")]
    pub kms_key_id: String,
}

// MetadataEntry denotes name and value.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MetadataEntry {
    #[serde(rename = "Name", default)]
    pub name: String,
    #[serde(rename = "Value", default)]
    pub value: String,
}

// S3Location specifies s3 location that receives result of a restore object request
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct S3Location {
    #[serde(rename = "BucketName", default, skip_serializing_if = "String::is_empty")]
    pub bucket_name: String,
    #[serde(rename = "Encryption", default)]
    pub encryption: Encryption,
    #[serde(rename = "Prefix", default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(rename = "StorageClass", default, skip_serializing_if = "String::is_empty")]
    pub storage_class: String,
    #[serde(rename = "Tagging", default, skip_serializing_if = "Option::is_none")]
    pub tagging: Option<tags::Tags>,
    #[serde(rename = "UserMetadata", default)]
    pub user_metadata: Vec<MetadataEntry>,
}

// OutputLocation specifies bucket where object needs to be restored
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OutputLocation {
    #[serde(rename = "S3", default)]
    pub s3: S3Location,
}

impl OutputLocation {
    // IsEmpty returns true if output location not specified.
    pub fn is_blank(&self) -> bool {
        self.s3.bucket_name == ""
    }
}

// SelectParameters specifies sql select parameters
// The embedded s3select.S3Select is shared (Arc): it is immutable once parsed and cannot be deep-cloned.
#[derive(Clone, Default)]
pub struct SelectParameters {
    // embedded s3select.S3Select
    pub s3_select: Arc<s3select::S3Select>,
}

impl std::ops::Deref for SelectParameters {
    type Target = s3select::S3Select;
    fn deref(&self) -> &s3select::S3Select {
        &self.s3_select
    }
}

impl std::fmt::Debug for SelectParameters {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SelectParameters")
            .field("Expression", &self.s3_select.expression)
            .field("ExpressionType", &self.s3_select.expression_type)
            .finish()
    }
}

impl Serialize for SelectParameters {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("SelectParameters", 2)?;
        state.serialize_field("Expression", &self.s3_select.expression)?;
        state.serialize_field("ExpressionType", &self.s3_select.expression_type)?;
        state.end()
    }
}

impl<'de> Deserialize<'de> for SelectParameters {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let sub = s3select::SubS3Select::deserialize(deserializer)?;
        let mut sel = s3select::S3Select::default();
        sel.from_sub(sub).map_err(serde::de::Error::custom)?;
        Ok(SelectParameters { s3_select: Arc::new(sel) })
    }
}

impl SelectParameters {
    // IsEmpty returns true if no select parameters set
    pub fn is_blank(this: &Option<SelectParameters>) -> bool {
        this.is_none()
    }
}

pub static SELECT_PARAMS_XML_NAME: &str = "SelectParameters";

impl SelectParameters {
}

// RestoreObjectRequest - xml to restore a transitioned object
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "RestoreRequest")]
pub struct RestoreObjectRequest {
    #[serde(skip)]
    pub xml_name: xml::Name, // `xml:"http://s3.amazonaws.com/doc/2006-03-01/ RestoreRequest" json:"-"`
    #[serde(rename = "Days", default, skip_serializing_if = "is_zero_i32")]
    pub days: i32,
    #[serde(rename = "Type", default, skip_serializing_if = "String::is_empty")]
    pub type_: RestoreRequestType,
    #[serde(rename = "Tier", default)]
    pub tier: String,
    #[serde(rename = "Description", default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(rename = "SelectParameters", default, skip_serializing_if = "Option::is_none")]
    pub select_parameters: Option<SelectParameters>,
    #[serde(rename = "OutputLocation", default)]
    pub output_location: OutputLocation,
}

fn is_zero_i32(value: &i32) -> bool { *value == 0 }

// Maximum 2MiB size per restore object request.
pub const MAX_RESTORE_OBJECT_REQUEST_SIZE: i64 = 2 << 20;

// parseRestoreRequest parses RestoreObjectRequest from xml
pub fn parse_restore_request(reader: impl std::io::Read) -> Result<RestoreObjectRequest> {
    let mut raw = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(reader, MAX_RESTORE_OBJECT_REQUEST_SIZE as u64), &mut raw)?;
    xml::decode_first(&raw)
}

// restoreObjStatus represents a restore-object's status. It can be either
// ongoing or completed.
#[derive(Debug, Clone, Default)]
pub struct RestoreObjStatus {
    pub ongoing: bool,
    pub expiry: Timestamp,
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

//go:generate stringer -type lcEventSrc -trimprefix lcEventSrc_ $GOFILE
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct LcEventSrc(pub u8);

//nolint:staticcheck,revive // Underscores are used here to indicate where common prefix ends and the enumeration name begins
pub const LC_EVENT_SRC_NONE: LcEventSrc = LcEventSrc(0);

pub const LC_EVENT_SRC_HEAL: LcEventSrc = LcEventSrc(1);

pub const LC_EVENT_SRC_SCANNER: LcEventSrc = LcEventSrc(2);

pub const LC_EVENT_SRC_DECOM: LcEventSrc = LcEventSrc(3);

pub const LC_EVENT_SRC_REBAL: LcEventSrc = LcEventSrc(4);

pub const LC_EVENT_SRC_S3_HEAD_OBJECT: LcEventSrc = LcEventSrc(5);

pub const LC_EVENT_SRC_S3_GET_OBJECT: LcEventSrc = LcEventSrc(6);

pub const LC_EVENT_SRC_S3_LIST_OBJECTS: LcEventSrc = LcEventSrc(7);

pub const LC_EVENT_SRC_S3_PUT_OBJECT: LcEventSrc = LcEventSrc(8);

pub const LC_EVENT_SRC_S3_COPY_OBJECT: LcEventSrc = LcEventSrc(9);

pub const LC_EVENT_SRC_S3_COMPLETE_MULTIPART_UPLOAD: LcEventSrc = LcEventSrc(10);

//revive:enable:var-naming
#[derive(Debug, Clone, Default)]
pub struct LcAuditEvent {
    // embedded lifecycle.Event
    pub event: lifecycle::Event,
    pub source: LcEventSrc,
}

impl std::ops::Deref for LcAuditEvent {
    type Target = lifecycle::Event;
    fn deref(&self) -> &lifecycle::Event {
        &self.event
    }
}

impl LcAuditEvent {
    pub fn tags(&self) -> HashMap<String, String> {
        let event = &self.event;
        let src = self.source;
        const ILM_SRC: &str = "ilm-src";
        const ILM_ACTION: &str = "ilm-action";
        const ILM_DUE: &str = "ilm-due";
        const ILM_RULE_ID: &str = "ilm-rule-id";
        const ILM_TIER: &str = "ilm-tier";
        const ILM_NEWER_NONCURRENT_VERSIONS: &str = "ilm-newer-noncurrent-versions";
        const ILM_NONCURRENT_DAYS: &str = "ilm-noncurrent-days";
        let mut tags: HashMap<String, String> = HashMap::with_capacity(5);
        if src > LC_EVENT_SRC_NONE {
            tags.insert(ILM_SRC.to_string(), src.string());
        }
        tags.insert(ILM_ACTION.to_string(), event.action.string());
        tags.insert(ILM_RULE_ID.to_string(), event.rule_id.clone());

        if !event.due.is_zero() {
            tags.insert(ILM_DUE.to_string(), event.due.format("%Y%m%dT%H%M%SZ").to_string());
        }

        // rule with Transition/NoncurrentVersionTransition in effect
        if event.storage_class != "" {
            tags.insert(ILM_TIER.to_string(), event.storage_class.clone());
        }

        // rule with NewernoncurrentVersions in effect
        if event.newer_noncurrent_versions > 0 {
            tags.insert(ILM_NEWER_NONCURRENT_VERSIONS.to_string(), (event.newer_noncurrent_versions as i64).to_string());
        }
        if event.noncurrent_days > 0 {
            tags.insert(ILM_NONCURRENT_DAYS.to_string(), (event.noncurrent_days as i64).to_string());
        }
        tags
    }
}

pub fn new_lifecycle_audit_event(src: LcEventSrc, event: lifecycle::Event) -> LcAuditEvent {
    LcAuditEvent {
        event: event,
        source: src,
    }
}

fn __() {
    // An "invalid array index" compiler error signifies that the constant values have changed.
    // Re-run the stringer command to generate them again.
    let x: [(); 1] = [()];
    let _ = x[LC_EVENT_SRC_NONE.0 as usize - 0];
    let _ = x[LC_EVENT_SRC_HEAL.0 as usize - 1];
    let _ = x[LC_EVENT_SRC_SCANNER.0 as usize - 2];
    let _ = x[LC_EVENT_SRC_DECOM.0 as usize - 3];
    let _ = x[LC_EVENT_SRC_REBAL.0 as usize - 4];
    let _ = x[LC_EVENT_SRC_S3_HEAD_OBJECT.0 as usize - 5];
    let _ = x[LC_EVENT_SRC_S3_GET_OBJECT.0 as usize - 6];
    let _ = x[LC_EVENT_SRC_S3_LIST_OBJECTS.0 as usize - 7];
    let _ = x[LC_EVENT_SRC_S3_PUT_OBJECT.0 as usize - 8];
    let _ = x[LC_EVENT_SRC_S3_COPY_OBJECT.0 as usize - 9];
    let _ = x[LC_EVENT_SRC_S3_COMPLETE_MULTIPART_UPLOAD.0 as usize - 10];
}

pub const _LC_EVENT_SRC_NAME: &str = "NoneHealScannerDecomRebals3HeadObjects3GetObjects3ListObjectss3PutObjects3CopyObjects3CompleteMultipartUpload";

pub static _LC_EVENT_SRC_INDEX: [u8; 12] = [0, 4, 8, 15, 20, 25, 37, 48, 61, 72, 84, 109];

impl LcEventSrc {
    pub fn string(&self) -> String {
        let i = self.0 as i64;
        let index = (i - 0) as i64;
        if i < 0 || index as usize >= _LC_EVENT_SRC_INDEX.len() - 1 {
            return format!("{}{}{}", "lcEventSrc(", i, ")");
        }
        _LC_EVENT_SRC_NAME[_LC_EVENT_SRC_INDEX[index as usize] as usize.._LC_EVENT_SRC_INDEX[index as usize + 1] as usize].to_string()
    }
}
