//! msgp codecs (generated shape, hand-kept) of the batch job common types; they live with the types (inherent impls
//! must sit in the crate of the type). The wire format is the Go `msgp` map encoding, unchanged.
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;
use crate::prelude::*;
use s3lite_msgp as msgp;

impl BatchJobSnowball {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 6);
        o = msgp::append_string(o, "Disable");
        match z.disable.as_ref() {
            None => { o = msgp::append_nil(o); }
            Some(zv1) => {
            o = msgp::append_bool(o, *zv1);
            }
        }
        o = msgp::append_string(o, "Batch");
        match z.batch.as_ref() {
            None => { o = msgp::append_nil(o); }
            Some(zv2) => {
            o = msgp::append_int(o, (*zv2) as i64);
            }
        }
        o = msgp::append_string(o, "InMemory");
        match z.in_memory.as_ref() {
            None => { o = msgp::append_nil(o); }
            Some(zv3) => {
            o = msgp::append_bool(o, *zv3);
            }
        }
        o = msgp::append_string(o, "Compress");
        match z.compress.as_ref() {
            None => { o = msgp::append_nil(o); }
            Some(zv4) => {
            o = msgp::append_bool(o, *zv4);
            }
        }
        o = msgp::append_string(o, "SmallerThan");
        match z.smaller_than.as_ref() {
            None => { o = msgp::append_nil(o); }
            Some(zv5) => {
            o = msgp::append_string(o, zv5);
            }
        }
        o = msgp::append_string(o, "SkipErrs");
        match z.skip_errs.as_ref() {
            None => { o = msgp::append_nil(o); }
            Some(zv6) => {
            o = msgp::append_bool(o, *zv6);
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
                "Disable" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::read_nil_bytes(bytes)?;
                        z.disable = None;
                    } else {
                        let mut zv7 = msgp::opt_default(&z.disable);
                        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Disable"])?;
                        zv7 = v;
                        bytes = r;
                        z.disable = Some(zv7);
                    }
                }
                "Batch" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::read_nil_bytes(bytes)?;
                        z.batch = None;
                    } else {
                        let mut zv8 = msgp::opt_default(&z.batch);
                        let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["Batch"])?;
                        zv8 = v as _;
                        bytes = r;
                        z.batch = Some(zv8);
                    }
                }
                "InMemory" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::read_nil_bytes(bytes)?;
                        z.in_memory = None;
                    } else {
                        let mut zv9 = msgp::opt_default(&z.in_memory);
                        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["InMemory"])?;
                        zv9 = v;
                        bytes = r;
                        z.in_memory = Some(zv9);
                    }
                }
                "Compress" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::read_nil_bytes(bytes)?;
                        z.compress = None;
                    } else {
                        let mut zv10 = msgp::opt_default(&z.compress);
                        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Compress"])?;
                        zv10 = v;
                        bytes = r;
                        z.compress = Some(zv10);
                    }
                }
                "SmallerThan" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::read_nil_bytes(bytes)?;
                        z.smaller_than = None;
                    } else {
                        let mut zv11 = msgp::opt_default(&z.smaller_than);
                        let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["SmallerThan"])?;
                        zv11 = v.into();
                        bytes = r;
                        z.smaller_than = Some(zv11);
                    }
                }
                "SkipErrs" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::read_nil_bytes(bytes)?;
                        z.skip_errs = None;
                    } else {
                        let mut zv12 = msgp::opt_default(&z.skip_errs);
                        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["SkipErrs"])?;
                        zv12 = v;
                        bytes = r;
                        z.skip_errs = Some(zv12);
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

impl BatchJobSizeFilter {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "UpperBound");
        o = msgp::wrap(z.upper_bound.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "LowerBound");
        o = msgp::wrap(z.lower_bound.marshal_msg(o), &[])?;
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
                "UpperBound" => {
                    bytes = msgp::wrap(z.upper_bound.unmarshal_msg(bytes), &["UpperBound"])?;
                }
                "LowerBound" => {
                    bytes = msgp::wrap(z.lower_bound.unmarshal_msg(bytes), &["LowerBound"])?;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl BatchJobSize {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = bytes;
        o = msgp::append_int64(o, (*(&self.0)) as i64);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut bytes = bytes;
        let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["BatchJobSize"])?;
        self.0 = v as _;
        bytes = r;
        Ok(bytes)
    }
}

impl BatchJobRetry {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Attempts");
        o = msgp::append_int(o, (*(&z.attempts)) as i64);
        o = msgp::append_string(o, "Delay");
        o = msgp::append_duration(o, *(&z.delay) as i64);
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
                "Attempts" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["Attempts"])?;
                    z.attempts = v as _;
                    bytes = r;
                }
                "Delay" => {
                    let (v, r) = msgp::wrap(msgp::read_duration_bytes(bytes), &["Delay"])?;
                    z.delay = v as _;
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

impl BatchJobNotification {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Endpoint");
        o = msgp::append_string(o, &z.endpoint);
        o = msgp::append_string(o, "Token");
        o = msgp::append_string(o, &z.token);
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
                "Endpoint" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Endpoint"])?;
                    z.endpoint = v.into();
                    bytes = r;
                }
                "Token" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Token"])?;
                    z.token = v.into();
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

impl BatchJobKV {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Key");
        o = msgp::append_string(o, &z.key);
        o = msgp::append_string(o, "Value");
        o = msgp::append_string(o, &z.value);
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
                "Key" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Key"])?;
                    z.key = v.into();
                    bytes = r;
                }
                "Value" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Value"])?;
                    z.value = v.into();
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

