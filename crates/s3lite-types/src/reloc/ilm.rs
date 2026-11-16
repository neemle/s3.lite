//! Relocation step: see `reloc/mod.rs`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use s3lite_gostd::vendor::time::GoTime as _;
use s3lite_gostd::vendor::{io, net_http as http, time, xml};
use s3lite_kernel::domain::kernel::amztime;
use s3lite_bucket_rules::internal::bucket::{encryption as sse, lifecycle};
use s3lite_http::internal::http as xhttp;
use s3lite_s3client::pkg::tags;
use s3lite_s3select::internal::s3select;

// Go layout of the ISO 8601 basic format (`signature_v4::iso8601Format`, which stays with the signature code).
const iso8601Format: &str = "20060102T150405Z";

// TransitionStatus status of transition
pub const TransitionStatus: &str = "transition-status";

// TransitionedObjectName name of transitioned object
pub const TransitionedObjectName: &str = "transitioned-object";

// TransitionedVersionID is version of remote object
pub const TransitionedVersionID: &str = "transitioned-versionID";

// TransitionTier name of transition storage class
pub const TransitionTier: &str = "transition-tier";

// RestoreRequestType represents type of restore.
pub type RestoreRequestType = String;

// SelectRestoreRequest specifies select request. This is the only valid value
pub const SelectRestoreRequest: &str = "SELECT";

// Encryption specifies encryption setting on restored bucket
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Encryption {
    #[serde(rename = "EncryptionType", default)]
    pub EncryptionType: sse::Algorithm,
    #[serde(rename = "KMSContext", default, skip_serializing_if = "String::is_empty")]
    pub KMSContext: String,
    #[serde(rename = "KMSKeyId", default, skip_serializing_if = "String::is_empty")]
    pub KMSKeyID: String,
}

// MetadataEntry denotes name and value.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MetadataEntry {
    #[serde(rename = "Name", default)]
    pub Name: String,
    #[serde(rename = "Value", default)]
    pub Value: String,
}

// S3Location specifies s3 location that receives result of a restore object request
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct S3Location {
    #[serde(rename = "BucketName", default, skip_serializing_if = "String::is_empty")]
    pub BucketName: String,
    #[serde(rename = "Encryption", default)]
    pub Encryption: Encryption,
    #[serde(rename = "Prefix", default, skip_serializing_if = "String::is_empty")]
    pub Prefix: String,
    #[serde(rename = "StorageClass", default, skip_serializing_if = "String::is_empty")]
    pub StorageClass: String,
    #[serde(rename = "Tagging", default, skip_serializing_if = "Option::is_none")]
    pub Tagging: Option<tags::Tags>,
    #[serde(rename = "UserMetadata", default)]
    pub UserMetadata: Vec<MetadataEntry>,
}

// OutputLocation specifies bucket where object needs to be restored
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OutputLocation {
    #[serde(rename = "S3", default)]
    pub S3: S3Location,
}

impl OutputLocation {
    // IsEmpty returns true if output location not specified.
    pub fn IsEmpty(&self) -> bool {
        return self.S3.BucketName == "";
    }
}

// SelectParameters specifies sql select parameters
// The embedded s3select.S3Select is shared (Arc): it is immutable once parsed and cannot be deep-cloned.
#[derive(Clone, Default)]
pub struct SelectParameters {
    // embedded s3select.S3Select
    pub S3Select: Arc<s3select::S3Select>,
}

impl std::ops::Deref for SelectParameters {
    type Target = s3select::S3Select;
    fn deref(&self) -> &s3select::S3Select {
        &self.S3Select
    }
}

impl std::fmt::Debug for SelectParameters {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SelectParameters")
            .field("Expression", &self.S3Select.Expression)
            .field("ExpressionType", &self.S3Select.ExpressionType)
            .finish()
    }
}

impl Serialize for SelectParameters {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = serializer.serialize_struct("SelectParameters", 2)?;
        st.serialize_field("Expression", &self.S3Select.Expression)?;
        st.serialize_field("ExpressionType", &self.S3Select.ExpressionType)?;
        st.end()
    }
}

impl<'de> Deserialize<'de> for SelectParameters {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let sub = s3select::subS3Select::deserialize(deserializer)?;
        let mut sel = s3select::S3Select::default();
        sel.fromSub(sub).map_err(serde::de::Error::custom)?;
        Ok(SelectParameters { S3Select: Arc::new(sel) })
    }
}

impl SelectParameters {
    // IsEmpty returns true if no select parameters set
    pub fn IsEmpty(this: &Option<SelectParameters>) -> bool {
        return this.is_none();
    }
}

pub static selectParamsXMLName: &str = "SelectParameters";

impl SelectParameters {
    // UnmarshalXML - decodes XML data.
    pub fn UnmarshalXML(&mut self, d: &mut xml::Decoder, start: xml::StartElement) -> Result<()> {
        let mut start = start;
        // Essentially the same as S3Select barring the xml name.
        if start.Name.Local == selectParamsXMLName {
            start.Name = xml::Name { Space: "".to_string(), Local: "SelectRequest".to_string() };
        }
        let sel = Arc::get_mut(&mut self.S3Select).ok_or_else(|| anyhow!("SelectParameters is shared"))?;
        return sel.UnmarshalXML(d, &mut start);
    }
}

// RestoreObjectRequest - xml to restore a transitioned object
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "RestoreRequest")]
pub struct RestoreObjectRequest {
    #[serde(skip)]
    pub XMLName: xml::Name, // `xml:"http://s3.amazonaws.com/doc/2006-03-01/ RestoreRequest" json:"-"`
    #[serde(rename = "Days", default, skip_serializing_if = "is_zero_i32")]
    pub Days: i32,
    #[serde(rename = "Type", default, skip_serializing_if = "String::is_empty")]
    pub Type: RestoreRequestType,
    #[serde(rename = "Tier", default)]
    pub Tier: String,
    #[serde(rename = "Description", default, skip_serializing_if = "String::is_empty")]
    pub Description: String,
    #[serde(rename = "SelectParameters", default, skip_serializing_if = "Option::is_none")]
    pub SelectParameters: Option<SelectParameters>,
    #[serde(rename = "OutputLocation", default)]
    pub OutputLocation: OutputLocation,
}

fn is_zero_i32(v: &i32) -> bool { *v == 0 }

// Maximum 2MiB size per restore object request.
pub const maxRestoreObjectRequestSize: i64 = 2 << 20;

// parseRestoreRequest parses RestoreObjectRequest from xml
pub fn parseRestoreRequest(reader: impl std::io::Read) -> Result<RestoreObjectRequest> {
    let mut req = RestoreObjectRequest::default();
    xml::NewDecoder(std::io::Read::take(reader, maxRestoreObjectRequestSize as u64)).Decode(&mut req)?;
    Ok(req)
}

// restoreObjStatus represents a restore-object's status. It can be either
// ongoing or completed.
#[derive(Debug, Clone, Default)]
pub struct restoreObjStatus {
    pub ongoing: bool,
    pub expiry: Timestamp,
}

// ongoingRestoreObj constructs restoreObjStatus for an ongoing restore-object.
pub fn ongoingRestoreObj() -> restoreObjStatus {
    return restoreObjStatus {
        ongoing: true,
        ..Default::default()
    };
}

// completedRestoreObj constructs restoreObjStatus for a completed restore-object with given expiry.
pub fn completedRestoreObj(expiry: Timestamp) -> restoreObjStatus {
    return restoreObjStatus {
        ongoing: false,
        expiry: expiry,
    };
}

impl restoreObjStatus {
    // String returns x-amz-restore compatible representation of r.
    pub fn String(&self) -> String {
        if self.Ongoing() {
            return "ongoing-request=\"true\"".to_string();
        }
        return format!("ongoing-request=\"false\", expiry-date=\"{}\"", self.expiry.Format(http::TimeFormat));
    }

    // Expiry returns expiry of restored object and true if restore-object has completed.
    // Otherwise returns zero value of time.Time and false.
    pub fn Expiry(&self) -> (Timestamp, bool) {
        if self.Ongoing() {
            return (Timestamp::default(), false);
        }
        return (self.expiry, true);
    }

    // Ongoing returns true if restore-object is ongoing.
    pub fn Ongoing(&self) -> bool {
        return self.ongoing;
    }

    // OnDisk returns true if restored object contents exist in s3.lite. Otherwise returns false.
    // The restore operation could be in one of the following states,
    // - in progress (no content on s3.lite's disks yet)
    // - completed
    // - completed but expired (again, no content on s3.lite's disks)
    pub fn OnDisk(&self) -> bool {
        let (expiry, ok) = self.Expiry();
        if ok && Timestamp::now().is_before(expiry) {
            // completed
            return true;
        }
        return false; // in progress or completed but expired
    }
}

// parseRestoreObjStatus parses restoreHdr from AmzRestore header. If the value is valid it returns a
// restoreObjStatus value with the status and expiry (if any). Otherwise returns
// the empty value and an error indicating the parse failure.
pub fn parseRestoreObjStatus(restoreHdr: &str) -> Result<restoreObjStatus> {
    let tokens = restoreHdr.splitn(2, ",").collect::<Vec<_>>();
    let progressTokens = tokens[0].splitn(2, "=").collect::<Vec<_>>();
    if progressTokens.len() != 2 {
        return Err(anyhow!("x-amz-restore header malformed"));
    }
    if progressTokens[0].trim() != "ongoing-request" {
        return Err(anyhow!("x-amz-restore header malformed"));
    }

    match progressTokens[1] {
        "true" | "\"true\"" => { // true without double quotes is deprecated in Feb 2022
            if tokens.len() == 1 {
                return Ok(ongoingRestoreObj());
            }
        }
        "false" | "\"false\"" => { // false without double quotes is deprecated in Feb 2022
            if tokens.len() != 2 {
                return Err(anyhow!("x-amz-restore header malformed"));
            }
            let expiryTokens = tokens[1].splitn(2, "=").collect::<Vec<_>>();
            if expiryTokens.len() != 2 {
                return Err(anyhow!("x-amz-restore header malformed"));
            }
            if expiryTokens[0].trim() != "expiry-date" {
                return Err(anyhow!("x-amz-restore header malformed"));
            }
            let expiry = match amztime::ParseHeader(&expiryTokens[1].trim_matches('"')) {
                Ok(e) => e,
                Err(_) => return Err(anyhow!("x-amz-restore header malformed")),
            };
            return Ok(completedRestoreObj(expiry));
        }
        _ => {}
    }
    return Err(anyhow!("x-amz-restore header malformed"));
}

// isRestoredObjectOnDisk returns true if the restored object is on disk. Note
// this function must be called only if object version's transition status is
// complete.
pub fn isRestoredObjectOnDisk(meta: &HashMap<String, String>) -> bool {
    let onDisk = false;
    if let Some(restoreHdr) = meta.get(xhttp::AmzRestore) {
        if let Ok(restoreStatus) = parseRestoreObjStatus(restoreHdr) {
            return restoreStatus.OnDisk();
        }
    }
    return onDisk;
}

//go:generate stringer -type lcEventSrc -trimprefix lcEventSrc_ $GOFILE
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct lcEventSrc(pub u8);

//nolint:staticcheck,revive // Underscores are used here to indicate where common prefix ends and the enumeration name begins
pub const lcEventSrc_None: lcEventSrc = lcEventSrc(0);

pub const lcEventSrc_Heal: lcEventSrc = lcEventSrc(1);

pub const lcEventSrc_Scanner: lcEventSrc = lcEventSrc(2);

pub const lcEventSrc_Decom: lcEventSrc = lcEventSrc(3);

pub const lcEventSrc_Rebal: lcEventSrc = lcEventSrc(4);

pub const lcEventSrc_s3HeadObject: lcEventSrc = lcEventSrc(5);

pub const lcEventSrc_s3GetObject: lcEventSrc = lcEventSrc(6);

pub const lcEventSrc_s3ListObjects: lcEventSrc = lcEventSrc(7);

pub const lcEventSrc_s3PutObject: lcEventSrc = lcEventSrc(8);

pub const lcEventSrc_s3CopyObject: lcEventSrc = lcEventSrc(9);

pub const lcEventSrc_s3CompleteMultipartUpload: lcEventSrc = lcEventSrc(10);

//revive:enable:var-naming
#[derive(Debug, Clone, Default)]
pub struct lcAuditEvent {
    // embedded lifecycle.Event
    pub Event: lifecycle::Event,
    pub source: lcEventSrc,
}

impl std::ops::Deref for lcAuditEvent {
    type Target = lifecycle::Event;
    fn deref(&self) -> &lifecycle::Event {
        &self.Event
    }
}

impl lcAuditEvent {
    pub fn Tags(&self) -> HashMap<String, String> {
        let event = &self.Event;
        let src = self.source;
        const ilmSrc: &str = "ilm-src";
        const ilmAction: &str = "ilm-action";
        const ilmDue: &str = "ilm-due";
        const ilmRuleID: &str = "ilm-rule-id";
        const ilmTier: &str = "ilm-tier";
        const ilmNewerNoncurrentVersions: &str = "ilm-newer-noncurrent-versions";
        const ilmNoncurrentDays: &str = "ilm-noncurrent-days";
        let mut tags: HashMap<String, String> = HashMap::with_capacity(5);
        if src > lcEventSrc_None {
            tags.insert(ilmSrc.to_string(), src.String());
        }
        tags.insert(ilmAction.to_string(), event.Action.String());
        tags.insert(ilmRuleID.to_string(), event.RuleID.clone());

        if !event.Due.is_zero() {
            tags.insert(ilmDue.to_string(), event.Due.Format(iso8601Format));
        }

        // rule with Transition/NoncurrentVersionTransition in effect
        if event.StorageClass != "" {
            tags.insert(ilmTier.to_string(), event.StorageClass.clone());
        }

        // rule with NewernoncurrentVersions in effect
        if event.NewerNoncurrentVersions > 0 {
            tags.insert(ilmNewerNoncurrentVersions.to_string(), (event.NewerNoncurrentVersions as i64).to_string());
        }
        if event.NoncurrentDays > 0 {
            tags.insert(ilmNoncurrentDays.to_string(), (event.NoncurrentDays as i64).to_string());
        }
        return tags;
    }
}

pub fn newLifecycleAuditEvent(src: lcEventSrc, event: lifecycle::Event) -> lcAuditEvent {
    return lcAuditEvent {
        Event: event,
        source: src,
    };
}

fn __() {
    // An "invalid array index" compiler error signifies that the constant values have changed.
    // Re-run the stringer command to generate them again.
    let x: [(); 1] = [()];
    let _ = x[lcEventSrc_None.0 as usize - 0];
    let _ = x[lcEventSrc_Heal.0 as usize - 1];
    let _ = x[lcEventSrc_Scanner.0 as usize - 2];
    let _ = x[lcEventSrc_Decom.0 as usize - 3];
    let _ = x[lcEventSrc_Rebal.0 as usize - 4];
    let _ = x[lcEventSrc_s3HeadObject.0 as usize - 5];
    let _ = x[lcEventSrc_s3GetObject.0 as usize - 6];
    let _ = x[lcEventSrc_s3ListObjects.0 as usize - 7];
    let _ = x[lcEventSrc_s3PutObject.0 as usize - 8];
    let _ = x[lcEventSrc_s3CopyObject.0 as usize - 9];
    let _ = x[lcEventSrc_s3CompleteMultipartUpload.0 as usize - 10];
}

pub const _lcEventSrc_name: &str = "NoneHealScannerDecomRebals3HeadObjects3GetObjects3ListObjectss3PutObjects3CopyObjects3CompleteMultipartUpload";

pub static _lcEventSrc_index: [u8; 12] = [0, 4, 8, 15, 20, 25, 37, 48, 61, 72, 84, 109];

impl lcEventSrc {
    pub fn String(&self) -> String {
        let i = self.0 as i64;
        let idx = (i - 0) as i64;
        if i < 0 || idx as usize >= _lcEventSrc_index.len() - 1 {
            return format!("{}{}{}", "lcEventSrc(", i, ")");
        }
        _lcEventSrc_name[_lcEventSrc_index[idx as usize] as usize.._lcEventSrc_index[idx as usize + 1] as usize].to_string()
    }
}
