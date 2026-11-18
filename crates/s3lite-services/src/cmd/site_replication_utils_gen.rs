//! PORT OF go-src/cmd/site-replication-utils_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;
use crate::prelude::*;

impl SiteResyncStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 6);
        o = msgp::append_string(o, "v");
        o = msgp::append_int(o, (*(&z.version)) as i64);
        o = msgp::append_string(o, "ss");
        o = msgp::wrap(z.status.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "did");
        o = msgp::append_string(o, &z.depl_id);
        o = msgp::append_string(o, "bkts");
        o = msgp::append_map_header(o, z.bucket_statuses.len() as u32);
        for (zv1, zv2) in z.bucket_statuses.iter() {
            o = msgp::append_string(o, zv1);
            o = msgp::wrap(zv2.marshal_msg(o), &[])?;
        }
        o = msgp::append_string(o, "tb");
        o = msgp::append_int(o, (*(&z.tot_buckets)) as i64);
        o = msgp::append_string(o, "cst");
        o = msgp::wrap(z.target_replication_resync_status.marshal_msg(o), &[])?;
        Ok(o)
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
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["Version"])?;
                    z.version = v as _;
                    bytes = r;
                }
                "ss" => {
                    bytes = msgp::wrap(z.status.unmarshal_msg(bytes), &["Status"])?;
                }
                "did" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DeplID"])?;
                    z.depl_id = v.into();
                    bytes = r;
                }
                "bkts" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["BucketStatuses"])?;
                        bytes = r;
                        let mut zv5 = std::mem::take(&mut z.bucket_statuses);
                        zv5.clear();
                        for _ in 0..n {
                            let mut zv3 = msgp::KeyDefault::key_default(&zv5);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["BucketStatuses"])?;
                            zv3 = v.into();
                            bytes = r;
                            let mut zv4 = msgp::ValDefault::val_default(&zv5);
                            bytes = msgp::wrap(zv4.unmarshal_msg(bytes), &["BucketStatuses"])?;
                            zv5.insert(zv3, zv4);
                        }
                        z.bucket_statuses = zv5;
                    }
                }
                "tb" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["TotBuckets"])?;
                    z.tot_buckets = v as _;
                    bytes = r;
                }
                "cst" => {
                    bytes = msgp::wrap(z.target_replication_resync_status.unmarshal_msg(bytes), &["TargetReplicationResyncStatus"])?;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

