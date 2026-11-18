//! PORT OF go-src/cmd/tier-last-day-stats_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl DailyAllTierStats {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut out = bytes;
        out = msgp::append_map_header(out, self.0.len() as u32);
        for (tier, stats) in self.0.iter() {
            out = msgp::append_string(out, tier);
            out = msgp::wrap(stats.marshal_msg(out), &[])?;
        }
        Ok(out)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (entry_count, mut rest) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["DailyAllTierStats"])?;
        self.0.clear();
        for _ in 0..entry_count {
            let (tier, after_key) = msgp::wrap(msgp::read_string_bytes(rest), &["DailyAllTierStats"])?;
            let mut stats = msgp::ValDefault::val_default(&self.0);
            rest = msgp::wrap(stats.unmarshal_msg(after_key), &["DailyAllTierStats"])?;
            self.0.insert(tier.into(), stats);
        }
        Ok(rest)
    }
}

impl LastDayTierStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut out = bytes;
        out = msgp::append_map_header(out, 2);
        out = msgp::append_string(out, "Bins");
        out = msgp::append_array_header(out, z.bins.len() as u32);
        for bin in z.bins.iter() {
            out = bin.marshal_msg(out);
        }
        out = msgp::append_string(out, "UpdatedAt");
        out = msgp::append_go_time(out, (*(&z.updated_at)).clone());
        Ok(out)
    }

    /// Reads the fixed size array of the bins.
    fn unmarshal_bins<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (bin_count, mut rest) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Bins"])?;
        if bin_count as usize != self.bins.len() {
            return Err(Error::new(msgp::ArrayError { wanted: self.bins.len() as u32, got: bin_count }));
        }
        for index in 0..bin_count {
            rest = msgp::wrap(self.bins[index as usize].unmarshal_msg(rest), &["Bins", &index.to_string()])?;
        }
        Ok(rest)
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
                "Bins" => bytes = z.unmarshal_bins(bytes)?,
                "UpdatedAt" => (z.updated_at, bytes) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["UpdatedAt"])?,
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests;
