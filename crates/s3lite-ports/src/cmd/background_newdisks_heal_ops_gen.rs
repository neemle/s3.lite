//! PORT OF go-src/cmd/background-newdisks-heal-ops_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;
use crate::prelude::*;

impl HealingTracker {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 29);
        o = msgp::append_string(o, "ID");
        o = msgp::append_string(o, &z.id);
        o = msgp::append_string(o, "PoolIndex");
        o = msgp::append_int(o, (*(&z.pool_index)) as i64);
        o = msgp::append_string(o, "SetIndex");
        o = msgp::append_int(o, (*(&z.set_index)) as i64);
        o = msgp::append_string(o, "DiskIndex");
        o = msgp::append_int(o, (*(&z.disk_index)) as i64);
        o = msgp::append_string(o, "Path");
        o = msgp::append_string(o, &z.path);
        o = msgp::append_string(o, "Endpoint");
        o = msgp::append_string(o, &z.endpoint);
        o = msgp::append_string(o, "Started");
        o = msgp::append_go_time(o, (*(&z.started)).clone());
        o = msgp::append_string(o, "LastUpdate");
        o = msgp::append_go_time(o, (*(&z.last_update)).clone());
        o = msgp::append_string(o, "ObjectsTotalCount");
        o = msgp::append_uint64(o, (*(&z.objects_total_count)) as u64);
        o = msgp::append_string(o, "ObjectsTotalSize");
        o = msgp::append_uint64(o, (*(&z.objects_total_size)) as u64);
        o = msgp::append_string(o, "ItemsHealed");
        o = msgp::append_uint64(o, (*(&z.items_healed)) as u64);
        o = msgp::append_string(o, "ItemsFailed");
        o = msgp::append_uint64(o, (*(&z.items_failed)) as u64);
        o = msgp::append_string(o, "BytesDone");
        o = msgp::append_uint64(o, (*(&z.bytes_done)) as u64);
        o = msgp::append_string(o, "BytesFailed");
        o = msgp::append_uint64(o, (*(&z.bytes_failed)) as u64);
        o = msgp::append_string(o, "Bucket");
        o = msgp::append_string(o, &z.bucket);
        o = msgp::append_string(o, "Object");
        o = msgp::append_string(o, &z.object);
        o = msgp::append_string(o, "ResumeItemsHealed");
        o = msgp::append_uint64(o, (*(&z.resume_items_healed)) as u64);
        o = msgp::append_string(o, "ResumeItemsFailed");
        o = msgp::append_uint64(o, (*(&z.resume_items_failed)) as u64);
        o = msgp::append_string(o, "ResumeItemsSkipped");
        o = msgp::append_uint64(o, (*(&z.resume_items_skipped)) as u64);
        o = msgp::append_string(o, "ResumeBytesDone");
        o = msgp::append_uint64(o, (*(&z.resume_bytes_done)) as u64);
        o = msgp::append_string(o, "ResumeBytesFailed");
        o = msgp::append_uint64(o, (*(&z.resume_bytes_failed)) as u64);
        o = msgp::append_string(o, "ResumeBytesSkipped");
        o = msgp::append_uint64(o, (*(&z.resume_bytes_skipped)) as u64);
        o = msgp::append_string(o, "QueuedBuckets");
        o = msgp::append_array_header(o, z.queued_buckets.len() as u32);
        for zv1 in z.queued_buckets.iter() {
            o = msgp::append_string(o, zv1);
        }
        o = msgp::append_string(o, "HealedBuckets");
        o = msgp::append_array_header(o, z.healed_buckets.len() as u32);
        for zv2 in z.healed_buckets.iter() {
            o = msgp::append_string(o, zv2);
        }
        o = msgp::append_string(o, "HealID");
        o = msgp::append_string(o, &z.heal_id);
        o = msgp::append_string(o, "ItemsSkipped");
        o = msgp::append_uint64(o, (*(&z.items_skipped)) as u64);
        o = msgp::append_string(o, "BytesSkipped");
        o = msgp::append_uint64(o, (*(&z.bytes_skipped)) as u64);
        o = msgp::append_string(o, "RetryAttempts");
        o = msgp::append_uint64(o, (*(&z.retry_attempts)) as u64);
        o = msgp::append_string(o, "Finished");
        o = msgp::append_bool(o, *(&z.finished));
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
                "ID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ID"])?;
                    z.id = v.into();
                    bytes = r;
                }
                "PoolIndex" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["PoolIndex"])?;
                    z.pool_index = v as _;
                    bytes = r;
                }
                "SetIndex" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["SetIndex"])?;
                    z.set_index = v as _;
                    bytes = r;
                }
                "DiskIndex" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["DiskIndex"])?;
                    z.disk_index = v as _;
                    bytes = r;
                }
                "Path" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Path"])?;
                    z.path = v.into();
                    bytes = r;
                }
                "Endpoint" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Endpoint"])?;
                    z.endpoint = v.into();
                    bytes = r;
                }
                "Started" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["Started"])?;
                    z.started = v;
                    bytes = r;
                }
                "LastUpdate" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["LastUpdate"])?;
                    z.last_update = v;
                    bytes = r;
                }
                "ObjectsTotalCount" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["ObjectsTotalCount"])?;
                    z.objects_total_count = v as _;
                    bytes = r;
                }
                "ObjectsTotalSize" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["ObjectsTotalSize"])?;
                    z.objects_total_size = v as _;
                    bytes = r;
                }
                "ItemsHealed" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["ItemsHealed"])?;
                    z.items_healed = v as _;
                    bytes = r;
                }
                "ItemsFailed" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["ItemsFailed"])?;
                    z.items_failed = v as _;
                    bytes = r;
                }
                "BytesDone" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["BytesDone"])?;
                    z.bytes_done = v as _;
                    bytes = r;
                }
                "BytesFailed" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["BytesFailed"])?;
                    z.bytes_failed = v as _;
                    bytes = r;
                }
                "Bucket" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Bucket"])?;
                    z.bucket = v.into();
                    bytes = r;
                }
                "Object" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Object"])?;
                    z.object = v.into();
                    bytes = r;
                }
                "ResumeItemsHealed" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["ResumeItemsHealed"])?;
                    z.resume_items_healed = v as _;
                    bytes = r;
                }
                "ResumeItemsFailed" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["ResumeItemsFailed"])?;
                    z.resume_items_failed = v as _;
                    bytes = r;
                }
                "ResumeItemsSkipped" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["ResumeItemsSkipped"])?;
                    z.resume_items_skipped = v as _;
                    bytes = r;
                }
                "ResumeBytesDone" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["ResumeBytesDone"])?;
                    z.resume_bytes_done = v as _;
                    bytes = r;
                }
                "ResumeBytesFailed" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["ResumeBytesFailed"])?;
                    z.resume_bytes_failed = v as _;
                    bytes = r;
                }
                "ResumeBytesSkipped" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["ResumeBytesSkipped"])?;
                    z.resume_bytes_skipped = v as _;
                    bytes = r;
                }
                "QueuedBuckets" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["QueuedBuckets"])?;
                        bytes = r;
                        let mut zv4 = std::mem::take(&mut z.queued_buckets);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["QueuedBuckets", &zv5.to_string()])?;
                            zv3 = v.into();
                            bytes = r;
                            zv4.push(zv3);
                        }
                        z.queued_buckets = zv4;
                    }
                }
                "HealedBuckets" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["HealedBuckets"])?;
                        bytes = r;
                        let mut zv7 = std::mem::take(&mut z.healed_buckets);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["HealedBuckets", &zv8.to_string()])?;
                            zv6 = v.into();
                            bytes = r;
                            zv7.push(zv6);
                        }
                        z.healed_buckets = zv7;
                    }
                }
                "HealID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["HealID"])?;
                    z.heal_id = v.into();
                    bytes = r;
                }
                "ItemsSkipped" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["ItemsSkipped"])?;
                    z.items_skipped = v as _;
                    bytes = r;
                }
                "BytesSkipped" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["BytesSkipped"])?;
                    z.bytes_skipped = v as _;
                    bytes = r;
                }
                "RetryAttempts" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["RetryAttempts"])?;
                    z.retry_attempts = v as _;
                    bytes = r;
                }
                "Finished" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Finished"])?;
                    z.finished = v;
                    bytes = r;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

