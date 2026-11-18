//! PORT OF go-src/cmd/object-api-interface.go (BucketOptions) and its msgp codec (object-api-interface_gen.go): the
//! options of the ListBuckets / GetBucketInfo calls, moved down from s3lite-ports (W4 grid) because the grid transport
//! carries it as a payload of the peer S3 client calls.
#![warn(unused_must_use)]
use super::*;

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
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "Deleted");
        o = msgp::append_bool(o, *(&z.deleted));
        o = msgp::append_string(o, "Cached");
        o = msgp::append_bool(o, *(&z.cached));
        o = msgp::append_string(o, "NoMetadata");
        o = msgp::append_bool(o, *(&z.no_metadata));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Deleted" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Deleted"])?;
                    z.deleted = v;
                    bts = r;
                }
                "Cached" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Cached"])?;
                    z.cached = v;
                    bts = r;
                }
                "NoMetadata" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["NoMetadata"])?;
                    z.no_metadata = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}
