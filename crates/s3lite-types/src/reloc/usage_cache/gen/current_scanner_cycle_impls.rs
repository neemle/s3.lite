use crate::reloc::usage_cache::CurrentScannerCycle;
use crate::prelude::{Error, Result};
use crate::reloc::usage_cache::msgp;
use std::collections::HashMap;
use crate::reloc::msgp_read::{read_field, read_map_fields};

impl CurrentScannerCycle {
/// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let z = self;
        let mut remaining = bytes;
        remaining = msgp::append_map_header(remaining, 4);
        remaining = msgp::append_string(remaining, "current");
        remaining = msgp::append_uint64(remaining, (*(&z.current)) as u64);
        remaining = msgp::append_string(remaining, "next");
        remaining = msgp::append_uint64(remaining, (*(&z.next)) as u64);
        remaining = msgp::append_string(remaining, "started");
        remaining = msgp::append_go_time(remaining, (*(&z.started)).clone());
        remaining = msgp::append_string(remaining, "cycleCompleted");
        remaining = msgp::append_array_header(remaining, z.cycle_completed.len() as u32);
        for zv1 in z.cycle_completed.iter() {
            remaining = msgp::append_go_time(remaining, (*zv1).clone());
        }
        remaining
    }

/// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        read_map_fields(bytes, |field, bytes| match field {
            "current" => read_field(bytes, &["current"], msgp::read_uint64_bytes, |value| z.current = value as _),
            "next" => read_field(bytes, &["next"], msgp::read_uint64_bytes, |value| z.next = value as _),
            "started" => read_field(bytes, &["started"], msgp::read_go_time_bytes, |value| z.started = value),
            "cycleCompleted" => z.read_cycle_completed(bytes),
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })
    }

fn read_cycle_completed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (n, mut bytes) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["cycleCompleted"])?;
        let mut zv3 = std::mem::take(&mut self.cycle_completed);
        zv3.clear();
        for zv4 in 0..n {
            let (value, rest) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["cycleCompleted", &zv4.to_string()])?;
            bytes = rest;
            zv3.push(value);
        }
        self.cycle_completed = zv3;
        Ok(bytes)
    }
}
