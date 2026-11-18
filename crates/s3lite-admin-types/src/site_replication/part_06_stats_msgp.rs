//! msgp codecs of the site replication statistics (moved from cmd::bucket_stats_gen: inherent impls must live next to their types).
use crate::prelude::*;
use s3lite_msgp as msgp;

// PORTED(msgp): admin_types.RStat / admin_types.TimedErrStats / admin_types.LatencyStat. UNVERIFIED: the madmin-go module
// (v3.0.110) is not vendored in go-src, so the wire names are the Go field names (RStat: Count, Bytes;
// TimedErrStats: LastMinute, LastHour, Totals, ErrCounts; LatencyStat: Curr, Avg, Max). The decoders also
// accept the json tag spelling of these fields. Field order and types come from the Rust port of the module.
impl crate::RStat {
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Count");
        o = msgp::append_float64(o, self.count);
        o = msgp::append_string(o, "Bytes");
        o = msgp::append_int64(o, self.bytes);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (mut n, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Count" | "count" => {
                    let (v, r) = msgp::wrap(msgp::read_float64_bytes(bts), &["Count"])?;
                    self.count = v;
                    bts = r;
                }
                "Bytes" | "bytes" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["Bytes"])?;
                    self.bytes = v;
                    bts = r;
                }
                _ => bts = msgp::wrap(msgp::skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

impl crate::TimedErrStats {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = bytes;
        o = msgp::append_map_header(o, 4);
        o = msgp::append_string(o, "LastMinute");
        o = msgp::wrap(self.last_minute.marshal_msg(o), &["LastMinute"])?;
        o = msgp::append_string(o, "LastHour");
        o = msgp::wrap(self.last_hour.marshal_msg(o), &["LastHour"])?;
        o = msgp::append_string(o, "Totals");
        o = msgp::wrap(self.totals.marshal_msg(o), &["Totals"])?;
        o = msgp::append_string(o, "ErrCounts");
        o = msgp::append_map_header(o, self.err_counts.len() as u32);
        for (k, v) in self.err_counts.iter() {
            o = msgp::append_string(o, k);
            o = msgp::append_int(o, *v as i64);
        }
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "LastMinute" | "lastMinute" => bytes = msgp::wrap(self.last_minute.unmarshal_msg(bytes), &["LastMinute"])?,
                "LastHour" | "lastHour" => bytes = msgp::wrap(self.last_hour.unmarshal_msg(bytes), &["LastHour"])?,
                "Totals" | "totals" => bytes = msgp::wrap(self.totals.unmarshal_msg(bytes), &["Totals"])?,
                "ErrCounts" | "errCounts" => bytes = self.unmarshal_err_counts(bytes)?,
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }

    // unmarshalErrCounts decodes the error counts; a nil map decodes as an empty one here (the Rust field has no nil)
    fn unmarshal_err_counts<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        self.err_counts.clear();
        if msgp::is_nil(bytes) {
            return msgp::wrap(msgp::read_nil_bytes(bytes), &["ErrCounts"]);
        }
        let (mut m, mut r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["ErrCounts"])?;
        while m > 0 {
            m -= 1;
            let (k, r2) = msgp::wrap(msgp::read_string_bytes(r), &["ErrCounts"])?;
            let (v, r3) = msgp::wrap(msgp::read_int_bytes(r2), &["ErrCounts", &k])?;
            self.err_counts.insert(k, v as i32);
            r = r3;
        }
        Ok(r)
    }
}

impl crate::LatencyStat {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = bytes;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "Curr");
        o = msgp::append_duration(o, self.curr.as_nanos() as i64);
        o = msgp::append_string(o, "Avg");
        o = msgp::append_duration(o, self.avg.as_nanos() as i64);
        o = msgp::append_string(o, "Max");
        o = msgp::append_duration(o, self.max.as_nanos() as i64);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Curr" | "curr" => {
                    let (v, r) = msgp::wrap(msgp::read_duration_bytes(bytes), &["Curr"])?;
                    self.curr = std::time::Duration::from_nanos(v.max(0) as u64);
                    bytes = r;
                }
                "Avg" | "avg" => {
                    let (v, r) = msgp::wrap(msgp::read_duration_bytes(bytes), &["Avg"])?;
                    self.avg = std::time::Duration::from_nanos(v.max(0) as u64);
                    bytes = r;
                }
                "Max" | "max" => {
                    let (v, r) = msgp::wrap(msgp::read_duration_bytes(bytes), &["Max"])?;
                    self.max = std::time::Duration::from_nanos(v.max(0) as u64);
                    bytes = r;
                }
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}
