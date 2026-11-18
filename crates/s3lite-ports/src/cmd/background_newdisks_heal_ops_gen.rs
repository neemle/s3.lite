//! PORT OF go-src/cmd/background-newdisks-heal-ops_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;
use crate::prelude::*;

impl HealingTracker {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "ID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ID"])?;
                    z.id = v.into();
                    bts = r;
                }
                "PoolIndex" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["PoolIndex"])?;
                    z.pool_index = v as _;
                    bts = r;
                }
                "SetIndex" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["SetIndex"])?;
                    z.set_index = v as _;
                    bts = r;
                }
                "DiskIndex" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["DiskIndex"])?;
                    z.disk_index = v as _;
                    bts = r;
                }
                "Path" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Path"])?;
                    z.path = v.into();
                    bts = r;
                }
                "Endpoint" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Endpoint"])?;
                    z.endpoint = v.into();
                    bts = r;
                }
                "Started" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["Started"])?;
                    z.started = v;
                    bts = r;
                }
                "LastUpdate" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["LastUpdate"])?;
                    z.last_update = v;
                    bts = r;
                }
                "ObjectsTotalCount" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["ObjectsTotalCount"])?;
                    z.objects_total_count = v as _;
                    bts = r;
                }
                "ObjectsTotalSize" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["ObjectsTotalSize"])?;
                    z.objects_total_size = v as _;
                    bts = r;
                }
                "ItemsHealed" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["ItemsHealed"])?;
                    z.items_healed = v as _;
                    bts = r;
                }
                "ItemsFailed" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["ItemsFailed"])?;
                    z.items_failed = v as _;
                    bts = r;
                }
                "BytesDone" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["BytesDone"])?;
                    z.bytes_done = v as _;
                    bts = r;
                }
                "BytesFailed" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["BytesFailed"])?;
                    z.bytes_failed = v as _;
                    bts = r;
                }
                "Bucket" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Bucket"])?;
                    z.bucket = v.into();
                    bts = r;
                }
                "Object" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Object"])?;
                    z.object = v.into();
                    bts = r;
                }
                "ResumeItemsHealed" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["ResumeItemsHealed"])?;
                    z.resume_items_healed = v as _;
                    bts = r;
                }
                "ResumeItemsFailed" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["ResumeItemsFailed"])?;
                    z.resume_items_failed = v as _;
                    bts = r;
                }
                "ResumeItemsSkipped" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["ResumeItemsSkipped"])?;
                    z.resume_items_skipped = v as _;
                    bts = r;
                }
                "ResumeBytesDone" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["ResumeBytesDone"])?;
                    z.resume_bytes_done = v as _;
                    bts = r;
                }
                "ResumeBytesFailed" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["ResumeBytesFailed"])?;
                    z.resume_bytes_failed = v as _;
                    bts = r;
                }
                "ResumeBytesSkipped" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["ResumeBytesSkipped"])?;
                    z.resume_bytes_skipped = v as _;
                    bts = r;
                }
                "QueuedBuckets" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["QueuedBuckets"])?;
                        bts = r;
                        let mut zv4 = std::mem::take(&mut z.queued_buckets);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["QueuedBuckets", &zv5.to_string()])?;
                            zv3 = v.into();
                            bts = r;
                            zv4.push(zv3);
                        }
                        z.queued_buckets = zv4;
                    }
                }
                "HealedBuckets" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["HealedBuckets"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.healed_buckets);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["HealedBuckets", &zv8.to_string()])?;
                            zv6 = v.into();
                            bts = r;
                            zv7.push(zv6);
                        }
                        z.healed_buckets = zv7;
                    }
                }
                "HealID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["HealID"])?;
                    z.heal_id = v.into();
                    bts = r;
                }
                "ItemsSkipped" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["ItemsSkipped"])?;
                    z.items_skipped = v as _;
                    bts = r;
                }
                "BytesSkipped" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["BytesSkipped"])?;
                    z.bytes_skipped = v as _;
                    bts = r;
                }
                "RetryAttempts" => {
                    let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bts), &["RetryAttempts"])?;
                    z.retry_attempts = v as _;
                    bts = r;
                }
                "Finished" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Finished"])?;
                    z.finished = v;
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

