//! PORT OF go-src/cmd/object-api-interface.go (BucketOptions) and its msgp codec (object-api-interface_gen.go): the
//! options of the ListBuckets / GetBucketInfo calls, moved down from s3lite-ports (W4 grid) because the grid transport
//! carries it as a payload of the peer S3 client calls.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// BucketOptions provides options for ListBuckets and GetBucketInfo call.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BucketOptions {
    pub Deleted: bool, // true only when site replication is enabled
    pub Cached: bool,  // true only when we are requesting a cached response instead of hitting the disk for example ListBuckets() call.
    pub NoMetadata: bool,
}

impl BucketOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "Deleted");
        o = msgp::AppendBool(o, *(&z.Deleted));
        o = msgp::AppendString(o, "Cached");
        o = msgp::AppendBool(o, *(&z.Cached));
        o = msgp::AppendString(o, "NoMetadata");
        o = msgp::AppendBool(o, *(&z.NoMetadata));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Deleted" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Deleted"])?;
                    z.Deleted = v;
                    bts = r;
                }
                "Cached" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Cached"])?;
                    z.Cached = v;
                    bts = r;
                }
                "NoMetadata" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["NoMetadata"])?;
                    z.NoMetadata = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}
