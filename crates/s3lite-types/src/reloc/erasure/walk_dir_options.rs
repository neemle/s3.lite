use s3lite_msgp as msgp;
use crate::prelude::Result;
use crate::reloc::msgp_read::{read_field, read_map_fields};
use serde::{Deserialize, Serialize};

// WalkDirOptions provides options for WalkDir operations.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct WalkDirOptions {
    // Bucket to scanner
    #[serde(rename = "Bucket")]
    pub bucket: String,

    // Directory inside the bucket.
    #[serde(rename = "BaseDir")]
    pub base_dir: String,

    // Do a full recursive scan.
    #[serde(rename = "Recursive")]
    pub recursive: bool,

    // ReportNotFound will return StorageError::FileNotFound if all disks reports the BaseDir cannot be found.
    #[serde(rename = "ReportNotFound")]
    pub report_not_found: bool,

    // FilterPrefix will only return results with given prefix within folder.
    // Should never contain a slash.
    #[serde(rename = "FilterPrefix")]
    pub filter_prefix: String,

    // ForwardTo will forward to the given object path.
    #[serde(rename = "ForwardTo")]
    pub forward_to: String,

    // Limit the number of returned objects if > 0.
    #[serde(rename = "Limit")]
    pub limit: i32,

    // DiskID contains the disk ID of the disk.
    // Leave empty to not check disk ID.
    #[serde(rename = "DiskID")]
    pub disk_id: String,
}

impl WalkDirOptions {
/// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut remaining = bytes;
        remaining = msgp::append_map_header(remaining, 8);
        remaining = msgp::append_string(remaining, "Bucket");
        remaining = msgp::append_string(remaining, &z.bucket);
        remaining = msgp::append_string(remaining, "BaseDir");
        remaining = msgp::append_string(remaining, &z.base_dir);
        remaining = msgp::append_string(remaining, "Recursive");
        remaining = msgp::append_bool(remaining, *(&z.recursive));
        remaining = msgp::append_string(remaining, "ReportNotFound");
        remaining = msgp::append_bool(remaining, *(&z.report_not_found));
        remaining = msgp::append_string(remaining, "FilterPrefix");
        remaining = msgp::append_string(remaining, &z.filter_prefix);
        remaining = msgp::append_string(remaining, "ForwardTo");
        remaining = msgp::append_string(remaining, &z.forward_to);
        remaining = msgp::append_string(remaining, "Limit");
        remaining = msgp::append_int(remaining, (*(&z.limit)) as i64);
        remaining = msgp::append_string(remaining, "DiskID");
        remaining = msgp::append_string(remaining, &z.disk_id);
        Ok(remaining)
    }

/// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        read_map_fields(bytes, |field, bytes| match field {
            "Bucket" => read_field(bytes, &["Bucket"], msgp::read_string_bytes, |value| z.bucket = value.into()),
            "BaseDir" => read_field(bytes, &["BaseDir"], msgp::read_string_bytes, |value| z.base_dir = value.into()),
            "Recursive" => read_field(bytes, &["Recursive"], msgp::read_bool_bytes, |value| z.recursive = value),
            "ReportNotFound" => read_field(bytes, &["ReportNotFound"], msgp::read_bool_bytes, |value| z.report_not_found = value),
            "FilterPrefix" => read_field(bytes, &["FilterPrefix"], msgp::read_string_bytes, |value| z.filter_prefix = value.into()),
            "ForwardTo" => read_field(bytes, &["ForwardTo"], msgp::read_string_bytes, |value| z.forward_to = value.into()),
            "Limit" => read_field(bytes, &["Limit"], msgp::read_int_bytes, |value| z.limit = value as _),
            "DiskID" => read_field(bytes, &["DiskID"], msgp::read_string_bytes, |value| z.disk_id = value.into()),
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })
    }
}
