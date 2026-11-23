//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/bucket-replication-metrics_gen.go, go-src/cmd/bucket-replication-utils_gen.go, go-src/cmd/bucket-stats_gen.go, go-src/cmd/site-replication-metrics_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::prelude::Result;
use crate::reloc::replication::timed::RTimedMetrics;
use s3lite_msgp as msgp;

impl RTimedMetrics {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 4);
        output = msgp::append_string(output, "LastHour");
        output = self.last_hour.encode_msg(output);
        output = msgp::append_string(output, "SinceUptime");
        output = self.since_uptime.encode_msg(output);
        output = msgp::append_string(output, "LastMinute");
        output = self.last_minute.encode_msg(output);
        output = msgp::append_string(output, "ErrCounts");
        output = msgp::append_map_with(output, self.err_counts.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_int(output, *value as i64));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, R_TIMED_METRICS_FIELDS)
    }

    fn decode_field_last_hour<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.last_hour.unmarshal_msg(bytes), &["LastHour"])
    }

    fn decode_field_since_uptime<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.since_uptime.unmarshal_msg(bytes), &["SinceUptime"])
    }

    fn decode_field_last_minute<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.last_minute.unmarshal_msg(bytes), &["LastMinute"])
    }

    fn decode_field_err_counts<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.err_counts, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_int_bytes)), &["ErrCounts"])
    }
}

const R_TIMED_METRICS_FIELDS: &[msgp::FieldDecoder<RTimedMetrics>] = &[
    msgp::FieldDecoder { name: "LastHour", bit: 0, decode: RTimedMetrics::decode_field_last_hour },
    msgp::FieldDecoder { name: "SinceUptime", bit: 0, decode: RTimedMetrics::decode_field_since_uptime },
    msgp::FieldDecoder { name: "LastMinute", bit: 0, decode: RTimedMetrics::decode_field_last_minute },
    msgp::FieldDecoder { name: "ErrCounts", bit: 0, decode: RTimedMetrics::decode_field_err_counts },
];
