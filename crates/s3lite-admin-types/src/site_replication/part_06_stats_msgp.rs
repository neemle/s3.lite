//! msgp codecs of the site replication statistics (moved from cmd::bucket_stats_gen: inherent impls must live next to their types).
use crate::prelude::*;
use s3lite_msgp as msgp;
use super::*;

// PORTED(msgp): admin_types.RStat / admin_types.TimedErrStats / admin_types.LatencyStat. UNVERIFIED: the madmin-go module
// (v3.0.110) is not vendored in go-src, so the wire names are the Go field names (RStat: Count, Bytes;
// TimedErrStats: LastMinute, LastHour, Totals, ErrCounts; LatencyStat: Curr, Avg, Max). The decoders also
// accept the json tag spelling of these fields. Field order and types come from the Rust port of the module.
impl crate::RStat {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "Count");
        o = msgp::AppendFloat64(o, self.Count);
        o = msgp::AppendString(o, "Bytes");
        o = msgp::AppendInt64(o, self.Bytes);
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Count" | "count" => {
                    let (v, r) = msgp::Wrap(msgp::ReadFloat64Bytes(bts), &["Count"])?;
                    self.Count = v;
                    bts = r;
                }
                "Bytes" | "bytes" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Bytes"])?;
                    self.Bytes = v;
                    bts = r;
                }
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

impl crate::TimedErrStats {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendMapHeader(o, 4);
        o = msgp::AppendString(o, "LastMinute");
        o = msgp::Wrap(self.LastMinute.MarshalMsg(o), &["LastMinute"])?;
        o = msgp::AppendString(o, "LastHour");
        o = msgp::Wrap(self.LastHour.MarshalMsg(o), &["LastHour"])?;
        o = msgp::AppendString(o, "Totals");
        o = msgp::Wrap(self.Totals.MarshalMsg(o), &["Totals"])?;
        o = msgp::AppendString(o, "ErrCounts");
        o = msgp::AppendMapHeader(o, self.ErrCounts.len() as u32);
        for (k, v) in self.ErrCounts.iter() {
            o = msgp::AppendString(o, k);
            o = msgp::AppendInt(o, *v as i64);
        }
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "LastMinute" | "lastMinute" => bts = msgp::Wrap(self.LastMinute.UnmarshalMsg(bts), &["LastMinute"])?,
                "LastHour" | "lastHour" => bts = msgp::Wrap(self.LastHour.UnmarshalMsg(bts), &["LastHour"])?,
                "Totals" | "totals" => bts = msgp::Wrap(self.Totals.UnmarshalMsg(bts), &["Totals"])?,
                "ErrCounts" | "errCounts" => {
                    // Go: a nil map decodes as an empty one here (the Rust field has no nil)
                    self.ErrCounts.clear();
                    if msgp::IsNil(bts) {
                        bts = msgp::Wrap(msgp::ReadNilBytes(bts), &["ErrCounts"])?;
                    } else {
                        let (mut m, mut r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["ErrCounts"])?;
                        while m > 0 {
                            m -= 1;
                            let (k, r2) = msgp::Wrap(msgp::ReadStringBytes(r), &["ErrCounts"])?;
                            let (v, r3) = msgp::Wrap(msgp::ReadIntBytes(r2), &["ErrCounts", &k])?;
                            self.ErrCounts.insert(k, v as i32);
                            r = r3;
                        }
                        bts = r;
                    }
                }
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

impl crate::LatencyStat {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "Curr");
        o = msgp::AppendDuration(o, self.Curr.as_nanos() as i64);
        o = msgp::AppendString(o, "Avg");
        o = msgp::AppendDuration(o, self.Avg.as_nanos() as i64);
        o = msgp::AppendString(o, "Max");
        o = msgp::AppendDuration(o, self.Max.as_nanos() as i64);
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Curr" | "curr" => {
                    let (v, r) = msgp::Wrap(msgp::ReadDurationBytes(bts), &["Curr"])?;
                    self.Curr = std::time::Duration::from_nanos(v.max(0) as u64);
                    bts = r;
                }
                "Avg" | "avg" => {
                    let (v, r) = msgp::Wrap(msgp::ReadDurationBytes(bts), &["Avg"])?;
                    self.Avg = std::time::Duration::from_nanos(v.max(0) as u64);
                    bts = r;
                }
                "Max" | "max" => {
                    let (v, r) = msgp::Wrap(msgp::ReadDurationBytes(bts), &["Max"])?;
                    self.Max = std::time::Duration::from_nanos(v.max(0) as u64);
                    bts = r;
                }
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}
