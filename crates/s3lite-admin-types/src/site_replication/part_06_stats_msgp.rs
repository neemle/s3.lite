//! msgp codecs of the site replication statistics (moved from cmd::bucket_stats_gen: inherent impls must live next to their types).
use crate::prelude::Result;
use base64::Engine as _;
use s3lite_msgp as msgp;

// PORTED(msgp): admin_types.RStat / admin_types.TimedErrStats / admin_types.LatencyStat. UNVERIFIED: the madmin-go module
// (v3.0.110) is not vendored in go-src, so the wire names are the Go field names (RStat: Count, Bytes;
// TimedErrStats: LastMinute, LastHour, Totals, ErrCounts; LatencyStat: Curr, Avg, Max). The decoders also
// accept the json tag spelling of these fields. Field order and types come from the Rust port of the module.
impl crate::RStat {
    /// Appends the encoding to `buffer`; writing into memory cannot fail.
    pub fn encode_msg(&self, buffer: Vec<u8>) -> Vec<u8> {
        let mut output = buffer;
        output = msgp::append_map_header(output, 2);
        output = msgp::append_string(output, "Count");
        output = msgp::append_float64(output, self.count);
        output = msgp::append_string(output, "Bytes");
        output = msgp::append_int64(output, self.bytes);
        output
    }

    pub fn marshal_msg(&self, buffer: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(buffer))
    }

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (mut n, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Count" | "count" => {
                    let (value, rest) = msgp::wrap(msgp::read_float64_bytes(bts), &["Count"])?;
                    self.count = value;
                    bts = rest;
                }
                "Bytes" | "bytes" => {
                    let (value, rest) = msgp::wrap(msgp::read_int64_bytes(bts), &["Bytes"])?;
                    self.bytes = value;
                    bts = rest;
                }
                _ => bts = msgp::wrap(msgp::skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

impl crate::TimedErrStats {
    /// Appends the encoding to `bytes`; writing into memory cannot fail.
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut remaining = bytes;
        remaining = msgp::append_map_header(remaining, 4);
        remaining = msgp::append_string(remaining, "LastMinute");
        remaining = self.last_minute.encode_msg(remaining);
        remaining = msgp::append_string(remaining, "LastHour");
        remaining = self.last_hour.encode_msg(remaining);
        remaining = msgp::append_string(remaining, "Totals");
        remaining = self.totals.encode_msg(remaining);
        remaining = msgp::append_string(remaining, "ErrCounts");
        remaining = msgp::append_map_header(remaining, self.err_counts.len() as u32);
        for (k, value) in self.err_counts.iter() {
            remaining = msgp::append_string(remaining, k);
            remaining = msgp::append_int(remaining, *value as i64);
        }
        remaining
    }

    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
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
        let (mut entries, mut rest) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["ErrCounts"])?;
        while entries > 0 {
            entries -= 1;
            let (k, r2) = msgp::wrap(msgp::read_string_bytes(rest), &["ErrCounts"])?;
            let (value, r3) = msgp::wrap(msgp::read_int_bytes(r2), &["ErrCounts", &k])?;
            self.err_counts.insert(k, value as i32);
            rest = r3;
        }
        Ok(rest)
    }
}

impl crate::LatencyStat {
    /// Appends the encoding to `bytes`; writing into memory cannot fail.
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut remaining = bytes;
        remaining = msgp::append_map_header(remaining, 3);
        remaining = msgp::append_string(remaining, "Curr");
        remaining = msgp::append_duration(remaining, self.curr.as_nanos() as i64);
        remaining = msgp::append_string(remaining, "Avg");
        remaining = msgp::append_duration(remaining, self.avg.as_nanos() as i64);
        remaining = msgp::append_string(remaining, "Max");
        remaining = msgp::append_duration(remaining, self.max.as_nanos() as i64);
        remaining
    }

    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "Curr" | "curr" => {
                    let (value, rest) = msgp::wrap(msgp::read_duration_bytes(bytes), &["Curr"])?;
                    self.curr = std::time::Duration::from_nanos(value.max(0) as u64);
                    bytes = rest;
                }
                "Avg" | "avg" => {
                    let (value, rest) = msgp::wrap(msgp::read_duration_bytes(bytes), &["Avg"])?;
                    self.avg = std::time::Duration::from_nanos(value.max(0) as u64);
                    bytes = rest;
                }
                "Max" | "max" => {
                    let (value, rest) = msgp::wrap(msgp::read_duration_bytes(bytes), &["Max"])?;
                    self.max = std::time::Duration::from_nanos(value.max(0) as u64);
                    bytes = rest;
                }
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}
