use crate::types::PutObjectOptions;
use crate::client::object_ref::ObjectRef;

/// An upload as the internals see it: destination, size, options and the optional digests of the caller.
pub(in super::super) struct PutArgs<'a> {
    pub dest: ObjectRef<'a>,
    pub size: i64,
    pub opts: &'a PutObjectOptions,
    pub md5_base64: &'a str,
    pub sha256_hex: &'a str,
}
