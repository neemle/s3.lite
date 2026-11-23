//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/storage-datatypes_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::storage_datatypes::{DiskInfoOptions, DiskMetrics};
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

impl DiskInfoOptions {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "id");
        output = msgp::append_string(output, &self.disk_id);
        output = msgp::append_string(output, "m");
        output = msgp::append_bool(output, self.metrics);
        output = msgp::append_string(output, "np");
        output = msgp::append_bool(output, self.no_op);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, DISK_INFO_OPTIONS_FIELDS)
    }

    fn decode_field_disk_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.disk_id, msgp::read_string_bytes), &["DiskID"])
    }

    fn decode_field_metrics<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.metrics, msgp::read_bool_bytes), &["Metrics"])
    }

    fn decode_field_no_op<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.no_op, msgp::read_bool_bytes), &["NoOp"])
    }
}

const DISK_INFO_OPTIONS_FIELDS: &[msgp::FieldDecoder<DiskInfoOptions>] = &[
    msgp::FieldDecoder { name: "id", bit: 0, decode: DiskInfoOptions::decode_field_disk_id },
    msgp::FieldDecoder { name: "m", bit: 0, decode: DiskInfoOptions::decode_field_metrics },
    msgp::FieldDecoder { name: "np", bit: 0, decode: DiskInfoOptions::decode_field_no_op },
];

impl DiskMetrics {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 7);
        output = msgp::append_string(output, "LastMinute");
        output = msgp::append_map_with(output, self.last_minute.iter(), |output, key| msgp::append_string(output, key), |output, value| value.encode_msg(output));
        output = msgp::append_string(output, "APICalls");
        output = msgp::append_map_with(output, self.api_calls.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_uint64(output, *value as u64));
        output = msgp::append_string(output, "TotalWaiting");
        output = msgp::append_uint32(output, self.total_waiting as u32);
        output = msgp::append_string(output, "TotalErrorsAvailability");
        output = msgp::append_uint64(output, self.total_errors_availability as u64);
        output = msgp::append_string(output, "TotalErrorsTimeout");
        output = msgp::append_uint64(output, self.total_errors_timeout as u64);
        output = msgp::append_string(output, "TotalWrites");
        output = msgp::append_uint64(output, self.total_writes as u64);
        output = msgp::append_string(output, "TotalDeletes");
        output = msgp::append_uint64(output, self.total_deletes as u64);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, DISK_METRICS_FIELDS)
    }

    fn decode_field_last_minute<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.last_minute, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| slot.unmarshal_msg(bytes)), &["LastMinute"])
    }

    fn decode_field_api_calls<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.api_calls, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_uint64_bytes)), &["APICalls"])
    }

    fn decode_field_total_waiting<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total_waiting, msgp::read_uint32_bytes), &["TotalWaiting"])
    }

    fn decode_field_total_errors_availability<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total_errors_availability, msgp::read_uint64_bytes), &["TotalErrorsAvailability"])
    }

    fn decode_field_total_errors_timeout<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total_errors_timeout, msgp::read_uint64_bytes), &["TotalErrorsTimeout"])
    }

    fn decode_field_total_writes<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total_writes, msgp::read_uint64_bytes), &["TotalWrites"])
    }

    fn decode_field_total_deletes<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total_deletes, msgp::read_uint64_bytes), &["TotalDeletes"])
    }
}

const DISK_METRICS_FIELDS: &[msgp::FieldDecoder<DiskMetrics>] = &[
    msgp::FieldDecoder { name: "LastMinute", bit: 0, decode: DiskMetrics::decode_field_last_minute },
    msgp::FieldDecoder { name: "APICalls", bit: 0, decode: DiskMetrics::decode_field_api_calls },
    msgp::FieldDecoder { name: "TotalWaiting", bit: 0, decode: DiskMetrics::decode_field_total_waiting },
    msgp::FieldDecoder { name: "TotalErrorsAvailability", bit: 0, decode: DiskMetrics::decode_field_total_errors_availability },
    msgp::FieldDecoder { name: "TotalErrorsTimeout", bit: 0, decode: DiskMetrics::decode_field_total_errors_timeout },
    msgp::FieldDecoder { name: "TotalWrites", bit: 0, decode: DiskMetrics::decode_field_total_writes },
    msgp::FieldDecoder { name: "TotalDeletes", bit: 0, decode: DiskMetrics::decode_field_total_deletes },
];
