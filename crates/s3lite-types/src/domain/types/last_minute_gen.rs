//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/last-minute_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::domain::types::last_minute::{AccElem, LastMinuteHistogram, LastMinuteLatency};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::prelude::Result;
use s3lite_msgp as msgp;

impl AccElem {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "Total");
        output = msgp::append_int64(output, self.total as i64);
        output = msgp::append_string(output, "Size");
        output = msgp::append_int64(output, self.size as i64);
        output = msgp::append_string(output, "N");
        output = msgp::append_int64(output, self.n as i64);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, ACC_ELEM_FIELDS)
    }

    fn decode_field_total<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total, msgp::read_int64_bytes), &["Total"])
    }

    fn decode_field_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.size, msgp::read_int64_bytes), &["Size"])
    }

    fn decode_field_n<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.n, msgp::read_int64_bytes), &["N"])
    }
}

const ACC_ELEM_FIELDS: &[msgp::FieldDecoder<AccElem>] = &[
    msgp::FieldDecoder { name: "Total", bit: 0, decode: AccElem::decode_field_total },
    msgp::FieldDecoder { name: "Size", bit: 0, decode: AccElem::decode_field_size },
    msgp::FieldDecoder { name: "N", bit: 0, decode: AccElem::decode_field_n },
];

impl LastMinuteHistogram {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let output = bytes;
        msgp::append_array_with(output, self.0.iter(), |output, item| item.encode_msg(output))
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_fixed_array_into(bytes, &mut self.0[..], |bytes, slot| slot.unmarshal_msg(bytes)), &["LastMinuteHistogram"])
    }
}

impl LastMinuteLatency {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "Totals");
        output = msgp::append_array_with(output, self.totals.iter(), |output, item| item.encode_msg(output));
        output = msgp::append_string(output, "LastSec");
        output = msgp::append_int64(output, self.last_sec as i64);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, LAST_MINUTE_LATENCY_FIELDS)
    }

    fn decode_field_totals<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_fixed_array_into(bytes, &mut self.totals[..], |bytes, slot| slot.unmarshal_msg(bytes)), &["Totals"])
    }

    fn decode_field_last_sec<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_sec, msgp::read_int64_bytes), &["LastSec"])
    }
}

const LAST_MINUTE_LATENCY_FIELDS: &[msgp::FieldDecoder<LastMinuteLatency>] = &[
    msgp::FieldDecoder { name: "Totals", bit: 0, decode: LastMinuteLatency::decode_field_totals },
    msgp::FieldDecoder { name: "LastSec", bit: 0, decode: LastMinuteLatency::decode_field_last_sec },
];
