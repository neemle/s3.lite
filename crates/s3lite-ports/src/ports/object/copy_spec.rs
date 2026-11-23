use crate::cmd::object_api_interface::ObjectOptions;
use s3lite_types::cmd::ObjectInfo;

// CopySpec describes a server side copy: source and destination object with their options.
pub struct CopySpec<'a> {
    pub src_bucket: &'a str,
    pub src_object: &'a str,
    pub dst_bucket: &'a str,
    pub dst_object: &'a str,
    pub src_info: ObjectInfo,
    pub src_opts: ObjectOptions,
    pub dst_opts: ObjectOptions,
}
