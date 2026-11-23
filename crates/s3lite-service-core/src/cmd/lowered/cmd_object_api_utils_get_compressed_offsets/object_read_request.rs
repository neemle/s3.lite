use crate::cmd::HostPorts;
use s3lite_types::cmd::{HTTPRangeSpec, ObjectInfo};

/// What a read of one object needs to know to pick its reader.
pub struct ObjectReadRequest<'a> {
    pub config: HostPorts<'static>,
    pub object_info: &'a ObjectInfo,
    pub range: &'a Option<HTTPRangeSpec>,
    pub headers: &'a ::http::HeaderMap,
    pub part_number: i32,
    pub is_encrypted: bool,
}
