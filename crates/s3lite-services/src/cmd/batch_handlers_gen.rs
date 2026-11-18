//! PORT OF go-src/cmd/batch-handlers_gen.go, go-src/cmd/batch-job-common-types_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;
use crate::prelude::*;

impl BatchJobPrefix {
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::append_array_header(o, self.0.len() as u32);
        for zv1 in self.0.iter() {
            o = msgp::append_string(o, zv1);
        }
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        {
            let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["BatchJobPrefix"])?;
            bts = r;
            let mut zv3 = std::mem::take(&mut self.0);
            zv3.clear();
            for zv4 in 0..n {
                let mut zv2 = msgp::vec_default(&zv3);
                let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["BatchJobPrefix", &zv4.to_string()])?;
                zv2 = v.into();
                bts = r;
                zv3.push(zv2);
            }
            self.0 = zv3;
        }
        Ok(bts)
    }
}

impl BatchJobRequest {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 7);
        o = msgp::append_string(o, "ID");
        o = msgp::append_string(o, &z.id);
        o = msgp::append_string(o, "User");
        o = msgp::append_string(o, &z.user);
        o = msgp::append_string(o, "Started");
        o = msgp::append_go_time(o, (*(&z.started)).clone());
        o = msgp::append_string(o, "Replicate");
        match z.replicate.as_ref() {
            None => { o = msgp::append_nil(o); }
            Some(zv1) => {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
            }
        }
        o = msgp::append_string(o, "KeyRotate");
        match z.key_rotate.as_ref() {
            None => { o = msgp::append_nil(o); }
            Some(zv2) => {
            o = msgp::wrap(zv2.marshal_msg(o), &[])?;
            }
        }
        o = msgp::append_string(o, "Expire");
        match z.expire.as_ref() {
            None => { o = msgp::append_nil(o); }
            Some(zv3) => {
            o = msgp::wrap(zv3.marshal_msg(o), &[])?;
            }
        }
        o = msgp::append_string(o, "Submitter");
        match z.submitter.as_ref() {
            None => { o = msgp::append_nil(o); }
            Some(zv4) => {
            o = msgp::wrap(zv4.marshal_msg(o), &[])?;
            }
        }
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
                "User" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["User"])?;
                    z.user = v.into();
                    bts = r;
                }
                "Started" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["Started"])?;
                    z.started = v;
                    bts = r;
                }
                "Replicate" => {
                    if msgp::is_nil(bts) {
                        bts = msgp::read_nil_bytes(bts)?;
                        z.replicate = None;
                    } else {
                        let mut zv5 = msgp::opt_default(&z.replicate);
                        bts = msgp::wrap(zv5.unmarshal_msg(bts), &["Replicate"])?;
                        z.replicate = Some(zv5);
                    }
                }
                "KeyRotate" => {
                    if msgp::is_nil(bts) {
                        bts = msgp::read_nil_bytes(bts)?;
                        z.key_rotate = None;
                    } else {
                        let mut zv6 = msgp::opt_default(&z.key_rotate);
                        bts = msgp::wrap(zv6.unmarshal_msg(bts), &["KeyRotate"])?;
                        z.key_rotate = Some(zv6);
                    }
                }
                "Expire" => {
                    if msgp::is_nil(bts) {
                        bts = msgp::read_nil_bytes(bts)?;
                        z.expire = None;
                    } else {
                        let mut zv7 = msgp::opt_default(&z.expire);
                        bts = msgp::wrap(zv7.unmarshal_msg(bts), &["Expire"])?;
                        z.expire = Some(zv7);
                    }
                }
                "Submitter" => {
                    if msgp::is_nil(bts) {
                        bts = msgp::read_nil_bytes(bts)?;
                        z.submitter = None;
                    } else {
                        let mut zv8 = msgp::opt_arc_default(&z.submitter);
                        bts = msgp::wrap(zv8.unmarshal_msg(bts), &["Submitter"])?;
                        z.submitter = Some(Arc::new(zv8));
                    }
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl BatchJobInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 21);
        o = msgp::append_string(o, "v");
        o = msgp::append_int(o, (*(&z.version)) as i64);
        o = msgp::append_string(o, "jid");
        o = msgp::append_string(o, &z.job_id);
        o = msgp::append_string(o, "jt");
        o = msgp::append_string(o, &z.job_type);
        o = msgp::append_string(o, "st");
        o = msgp::append_go_time(o, (*(&z.start_time)).clone());
        o = msgp::append_string(o, "lu");
        o = msgp::append_go_time(o, (*(&z.last_update)).clone());
        o = msgp::append_string(o, "ra");
        o = msgp::append_int(o, (*(&z.retry_attempts)) as i64);
        o = msgp::append_string(o, "at");
        o = msgp::append_int(o, (*(&z.attempts)) as i64);
        o = msgp::append_string(o, "cmp");
        o = msgp::append_bool(o, *(&z.complete));
        o = msgp::append_string(o, "fld");
        o = msgp::append_bool(o, *(&z.failed));
        o = msgp::append_string(o, "lbkt");
        o = msgp::append_string(o, &z.bucket);
        o = msgp::append_string(o, "lobj");
        o = msgp::append_string(o, &z.object);
        o = msgp::append_string(o, "ob");
        o = msgp::append_int64(o, (*(&z.objects)) as i64);
        o = msgp::append_string(o, "dm");
        o = msgp::append_int64(o, (*(&z.delete_markers)) as i64);
        o = msgp::append_string(o, "obf");
        o = msgp::append_int64(o, (*(&z.objects_failed)) as i64);
        o = msgp::append_string(o, "dmf");
        o = msgp::append_int64(o, (*(&z.delete_markers_failed)) as i64);
        o = msgp::append_string(o, "bt");
        o = msgp::append_int64(o, (*(&z.bytes_transferred)) as i64);
        o = msgp::append_string(o, "bf");
        o = msgp::append_int64(o, (*(&z.bytes_failed)) as i64);
        o = msgp::append_string(o, "vsl");
        o = msgp::append_int64(o, (*(&z.versions_skipped_locked)) as i64);
        o = msgp::append_string(o, "kr");
        o = msgp::append_int64(o, (*(&z.keys_refused)) as i64);
        o = msgp::append_string(o, "fr");
        o = msgp::append_string(o, &z.failure_reason);
        o = msgp::append_string(o, "pr");
        o = msgp::append_string(o, &z.paused_reason);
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
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["Version"])?;
                    z.version = v as _;
                    bts = r;
                }
                "jid" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["JobID"])?;
                    z.job_id = v.into();
                    bts = r;
                }
                "jt" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["JobType"])?;
                    z.job_type = v.into();
                    bts = r;
                }
                "st" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["StartTime"])?;
                    z.start_time = v;
                    bts = r;
                }
                "lu" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["LastUpdate"])?;
                    z.last_update = v;
                    bts = r;
                }
                "ra" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["RetryAttempts"])?;
                    z.retry_attempts = v as _;
                    bts = r;
                }
                "at" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["Attempts"])?;
                    z.attempts = v as _;
                    bts = r;
                }
                "cmp" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Complete"])?;
                    z.complete = v;
                    bts = r;
                }
                "fld" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Failed"])?;
                    z.failed = v;
                    bts = r;
                }
                "lbkt" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Bucket"])?;
                    z.bucket = v.into();
                    bts = r;
                }
                "lobj" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Object"])?;
                    z.object = v.into();
                    bts = r;
                }
                "ob" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["Objects"])?;
                    z.objects = v as _;
                    bts = r;
                }
                "dm" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["DeleteMarkers"])?;
                    z.delete_markers = v as _;
                    bts = r;
                }
                "obf" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["ObjectsFailed"])?;
                    z.objects_failed = v as _;
                    bts = r;
                }
                "dmf" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["DeleteMarkersFailed"])?;
                    z.delete_markers_failed = v as _;
                    bts = r;
                }
                "bt" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["BytesTransferred"])?;
                    z.bytes_transferred = v as _;
                    bts = r;
                }
                "bf" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["BytesFailed"])?;
                    z.bytes_failed = v as _;
                    bts = r;
                }
                "vsl" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["VersionsSkippedLocked"])?;
                    z.versions_skipped_locked = v as _;
                    bts = r;
                }
                "kr" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["KeysRefused"])?;
                    z.keys_refused = v as _;
                    bts = r;
                }
                "fr" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["FailureReason"])?;
                    z.failure_reason = v.into();
                    bts = r;
                }
                "pr" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["PausedReason"])?;
                    z.paused_reason = v.into();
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

