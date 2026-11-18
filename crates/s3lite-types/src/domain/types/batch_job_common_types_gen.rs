//! msgp codecs (generated shape, hand-kept) of the batch job common types; they live with the types (inherent impls
//! must sit in the crate of the type). The wire format is the Go `msgp` map encoding, unchanged.
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;
use crate::prelude::*;
use s3lite_msgp as msgp;

impl BatchJobSnowball {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Disable" => {
                    if msgp::is_nil(bts) {
                        bts = msgp::read_nil_bytes(bts)?;
                        z.disable = None;
                    } else {
                        let mut zv7 = msgp::opt_default(&z.disable);
                        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Disable"])?;
                        zv7 = v;
                        bts = r;
                        z.disable = Some(zv7);
                    }
                }
                "Batch" => {
                    if msgp::is_nil(bts) {
                        bts = msgp::read_nil_bytes(bts)?;
                        z.batch = None;
                    } else {
                        let mut zv8 = msgp::opt_default(&z.batch);
                        let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["Batch"])?;
                        zv8 = v as _;
                        bts = r;
                        z.batch = Some(zv8);
                    }
                }
                "InMemory" => {
                    if msgp::is_nil(bts) {
                        bts = msgp::read_nil_bytes(bts)?;
                        z.in_memory = None;
                    } else {
                        let mut zv9 = msgp::opt_default(&z.in_memory);
                        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["InMemory"])?;
                        zv9 = v;
                        bts = r;
                        z.in_memory = Some(zv9);
                    }
                }
                "Compress" => {
                    if msgp::is_nil(bts) {
                        bts = msgp::read_nil_bytes(bts)?;
                        z.compress = None;
                    } else {
                        let mut zv10 = msgp::opt_default(&z.compress);
                        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Compress"])?;
                        zv10 = v;
                        bts = r;
                        z.compress = Some(zv10);
                    }
                }
                "SmallerThan" => {
                    if msgp::is_nil(bts) {
                        bts = msgp::read_nil_bytes(bts)?;
                        z.smaller_than = None;
                    } else {
                        let mut zv11 = msgp::opt_default(&z.smaller_than);
                        let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["SmallerThan"])?;
                        zv11 = v.into();
                        bts = r;
                        z.smaller_than = Some(zv11);
                    }
                }
                "SkipErrs" => {
                    if msgp::is_nil(bts) {
                        bts = msgp::read_nil_bytes(bts)?;
                        z.skip_errs = None;
                    } else {
                        let mut zv12 = msgp::opt_default(&z.skip_errs);
                        let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["SkipErrs"])?;
                        zv12 = v;
                        bts = r;
                        z.skip_errs = Some(zv12);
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

impl BatchJobSizeFilter {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "UpperBound");
        o = msgp::wrap(z.upper_bound.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "LowerBound");
        o = msgp::wrap(z.lower_bound.marshal_msg(o), &[])?;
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
                "UpperBound" => {
                    bts = msgp::wrap(z.upper_bound.unmarshal_msg(bts), &["UpperBound"])?;
                }
                "LowerBound" => {
                    bts = msgp::wrap(z.lower_bound.unmarshal_msg(bts), &["LowerBound"])?;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl BatchJobSize {
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::append_int64(o, (*(&self.0)) as i64);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["BatchJobSize"])?;
        self.0 = v as _;
        bts = r;
        Ok(bts)
    }
}

impl BatchJobRetry {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Attempts");
        o = msgp::append_int(o, (*(&z.attempts)) as i64);
        o = msgp::append_string(o, "Delay");
        o = msgp::append_duration(o, *(&z.delay) as i64);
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
                "Attempts" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["Attempts"])?;
                    z.attempts = v as _;
                    bts = r;
                }
                "Delay" => {
                    let (v, r) = msgp::wrap(msgp::read_duration_bytes(bts), &["Delay"])?;
                    z.delay = v as _;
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

impl BatchJobNotification {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Endpoint");
        o = msgp::append_string(o, &z.endpoint);
        o = msgp::append_string(o, "Token");
        o = msgp::append_string(o, &z.token);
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
                "Endpoint" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Endpoint"])?;
                    z.endpoint = v.into();
                    bts = r;
                }
                "Token" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Token"])?;
                    z.token = v.into();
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

impl BatchJobKV {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Key");
        o = msgp::append_string(o, &z.key);
        o = msgp::append_string(o, "Value");
        o = msgp::append_string(o, &z.value);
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
                "Key" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Key"])?;
                    z.key = v.into();
                    bts = r;
                }
                "Value" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Value"])?;
                    z.value = v.into();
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

