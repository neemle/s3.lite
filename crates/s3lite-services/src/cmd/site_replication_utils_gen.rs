//! PORT OF go-src/cmd/site-replication-utils_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

/// Reads the map of the resync status of the buckets into `statuses`.
fn unmarshal_bucket_statuses<'a>(statuses: &mut HashMap<String, ResyncStatusType>, bytes: &'a [u8]) -> Result<&'a [u8]> {
    let (entry_count, mut rest) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["BucketStatuses"])?;
    statuses.clear();
    for _ in 0..entry_count {
        let (bucket, after_key) = msgp::wrap(msgp::read_string_bytes(rest), &["BucketStatuses"])?;
        let mut status = msgp::ValDefault::val_default(&*statuses);
        rest = msgp::wrap(status.unmarshal_msg(after_key), &["BucketStatuses"])?;
        statuses.insert(bucket.into(), status);
    }
    Ok(rest)
}

impl SiteResyncStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut out = bytes;
        out = msgp::append_map_header(out, 6);
        out = msgp::append_string(out, "v");
        out = msgp::append_int(out, (*(&z.version)) as i64);
        out = msgp::append_string(out, "ss");
        out = msgp::wrap(z.status.marshal_msg(out), &[])?;
        out = msgp::append_string(out, "did");
        out = msgp::append_string(out, &z.depl_id);
        out = msgp::append_string(out, "bkts");
        out = msgp::append_map_header(out, z.bucket_statuses.len() as u32);
        for (bucket, status) in z.bucket_statuses.iter() {
            out = msgp::append_string(out, bucket);
            out = msgp::wrap(status.marshal_msg(out), &[])?;
        }
        out = msgp::append_string(out, "tb");
        out = msgp::append_int(out, (*(&z.tot_buckets)) as i64);
        out = msgp::append_string(out, "cst");
        out = msgp::wrap(z.target_replication_resync_status.marshal_msg(out), &[])?;
        Ok(out)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut field_count, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while field_count > 0 {
            field_count -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "v" => {
                    let (version, rest) = msgp::wrap(msgp::read_int_bytes(bytes), &["Version"])?;
                    z.version = version as _;
                    bytes = rest;
                }
                "ss" => bytes = msgp::wrap(z.status.unmarshal_msg(bytes), &["Status"])?,
                "did" => {
                    let (deployment_id, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["DeplID"])?;
                    z.depl_id = deployment_id.into();
                    bytes = rest;
                }
                "bkts" => bytes = unmarshal_bucket_statuses(&mut z.bucket_statuses, bytes)?,
                "tb" => {
                    let (total, rest) = msgp::wrap(msgp::read_int_bytes(bytes), &["TotBuckets"])?;
                    z.tot_buckets = total as _;
                    bytes = rest;
                }
                "cst" => bytes = msgp::wrap(z.target_replication_resync_status.unmarshal_msg(bytes), &["TargetReplicationResyncStatus"])?,
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests;
