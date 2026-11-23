//! PORT OF go-src/cmd/object-api-interface.go (BucketOptions) and its msgp codec (object-api-interface_gen.go): the
//! options of the ListBuckets / GetBucketInfo calls, moved down from s3lite-ports (W4 grid) because the grid transport
//! carries it as a payload of the peer S3 client calls.
#![warn(unused_must_use)]
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;
use serde::{Deserialize, Serialize};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

// BucketOptions provides options for ListBuckets and GetBucketInfo call.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BucketOptions {
    #[serde(rename = "Deleted")]
    pub deleted: bool, // true only when site replication is enabled
    #[serde(rename = "Cached")]
    pub cached: bool,  // true only when we are requesting a cached response instead of hitting the disk for example ListBuckets() call.
    #[serde(rename = "NoMetadata")]
    pub no_metadata: bool,
}

impl BucketOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut remaining = bytes;
        remaining = msgp::append_map_header(remaining, 3);
        remaining = msgp::append_string(remaining, "Deleted");
        remaining = msgp::append_bool(remaining, *(&z.deleted));
        remaining = msgp::append_string(remaining, "Cached");
        remaining = msgp::append_bool(remaining, *(&z.cached));
        remaining = msgp::append_string(remaining, "NoMetadata");
        remaining = msgp::append_bool(remaining, *(&z.no_metadata));
        Ok(remaining)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Deleted" => {
                    let (value, rest) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Deleted"])?;
                    z.deleted = value;
                    bytes = rest;
                }
                "Cached" => {
                    let (value, rest) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Cached"])?;
                    z.cached = value;
                    bytes = rest;
                }
                "NoMetadata" => {
                    let (value, rest) = msgp::wrap(msgp::read_bool_bytes(bytes), &["NoMetadata"])?;
                    z.no_metadata = value;
                    bytes = rest;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}
