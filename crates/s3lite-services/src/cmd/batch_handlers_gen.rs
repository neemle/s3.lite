//! PORT OF go-src/cmd/batch-handlers_gen.go, go-src/cmd/batch-job-common-types_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;
use crate::prelude::*;

impl BatchJobPrefix {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = bytes;
        o = msgp::append_array_header(o, self.0.len() as u32);
        for zv1 in self.0.iter() {
            o = msgp::append_string(o, zv1);
        }
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut bytes = bytes;
        {
            let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["BatchJobPrefix"])?;
            bytes = r;
            let mut zv3 = std::mem::take(&mut self.0);
            zv3.clear();
            for zv4 in 0..n {
                let mut zv2 = msgp::vec_default(&zv3);
                let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["BatchJobPrefix", &zv4.to_string()])?;
                zv2 = v.into();
                bytes = r;
                zv3.push(zv2);
            }
            self.0 = zv3;
        }
        Ok(bytes)
    }
}

impl BatchJobRequest {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
                "User" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["User"])?;
                    z.user = v.into();
                    bytes = r;
                }
                "Started" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["Started"])?;
                    z.started = v;
                    bytes = r;
                }
                "Replicate" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::read_nil_bytes(bytes)?;
                        z.replicate = None;
                    } else {
                        let mut zv5 = msgp::opt_default(&z.replicate);
                        bytes = msgp::wrap(zv5.unmarshal_msg(bytes), &["Replicate"])?;
                        z.replicate = Some(zv5);
                    }
                }
                "KeyRotate" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::read_nil_bytes(bytes)?;
                        z.key_rotate = None;
                    } else {
                        let mut zv6 = msgp::opt_default(&z.key_rotate);
                        bytes = msgp::wrap(zv6.unmarshal_msg(bytes), &["KeyRotate"])?;
                        z.key_rotate = Some(zv6);
                    }
                }
                "Expire" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::read_nil_bytes(bytes)?;
                        z.expire = None;
                    } else {
                        let mut zv7 = msgp::opt_default(&z.expire);
                        bytes = msgp::wrap(zv7.unmarshal_msg(bytes), &["Expire"])?;
                        z.expire = Some(zv7);
                    }
                }
                "Submitter" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::read_nil_bytes(bytes)?;
                        z.submitter = None;
                    } else {
                        let mut zv8 = msgp::opt_arc_default(&z.submitter);
                        bytes = msgp::wrap(zv8.unmarshal_msg(bytes), &["Submitter"])?;
                        z.submitter = Some(Arc::new(zv8));
                    }
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl BatchJobInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
                "jid" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["JobID"])?;
                    z.job_id = v.into();
                    bytes = r;
                }
                "jt" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["JobType"])?;
                    z.job_type = v.into();
                    bytes = r;
                }
                "st" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["StartTime"])?;
                    z.start_time = v;
                    bytes = r;
                }
                "lu" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["LastUpdate"])?;
                    z.last_update = v;
                    bytes = r;
                }
                "ra" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["RetryAttempts"])?;
                    z.retry_attempts = v as _;
                    bytes = r;
                }
                "at" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["Attempts"])?;
                    z.attempts = v as _;
                    bytes = r;
                }
                "cmp" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Complete"])?;
                    z.complete = v;
                    bytes = r;
                }
                "fld" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Failed"])?;
                    z.failed = v;
                    bytes = r;
                }
                "lbkt" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Bucket"])?;
                    z.bucket = v.into();
                    bytes = r;
                }
                "lobj" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Object"])?;
                    z.object = v.into();
                    bytes = r;
                }
                "ob" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Objects"])?;
                    z.objects = v as _;
                    bytes = r;
                }
                "dm" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["DeleteMarkers"])?;
                    z.delete_markers = v as _;
                    bytes = r;
                }
                "obf" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ObjectsFailed"])?;
                    z.objects_failed = v as _;
                    bytes = r;
                }
                "dmf" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["DeleteMarkersFailed"])?;
                    z.delete_markers_failed = v as _;
                    bytes = r;
                }
                "bt" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["BytesTransferred"])?;
                    z.bytes_transferred = v as _;
                    bytes = r;
                }
                "bf" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["BytesFailed"])?;
                    z.bytes_failed = v as _;
                    bytes = r;
                }
                "vsl" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["VersionsSkippedLocked"])?;
                    z.versions_skipped_locked = v as _;
                    bytes = r;
                }
                "kr" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["KeysRefused"])?;
                    z.keys_refused = v as _;
                    bytes = r;
                }
                "fr" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["FailureReason"])?;
                    z.failure_reason = v.into();
                    bytes = r;
                }
                "pr" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["PausedReason"])?;
                    z.paused_reason = v.into();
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

