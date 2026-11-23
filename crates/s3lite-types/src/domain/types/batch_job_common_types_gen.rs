//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/batch-job-common-types_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::domain::types::batch_job_common_types::{
    BatchJobKV, BatchJobNotification, BatchJobRetry, BatchJobSize, BatchJobSizeFilter,
    BatchJobSnowball,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::prelude::Result;
use s3lite_msgp as msgp;

impl BatchJobKV {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "Key");
        output = msgp::append_string(output, &self.key);
        output = msgp::append_string(output, "Value");
        output = msgp::append_string(output, &self.value);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_JOB_KV_FIELDS)
    }

    fn decode_field_key<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.key, msgp::read_string_bytes), &["Key"])
    }

    fn decode_field_value<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.value, msgp::read_string_bytes), &["Value"])
    }
}

const BATCH_JOB_KV_FIELDS: &[msgp::FieldDecoder<BatchJobKV>] = &[
    msgp::FieldDecoder { name: "Key", bit: 0, decode: BatchJobKV::decode_field_key },
    msgp::FieldDecoder { name: "Value", bit: 0, decode: BatchJobKV::decode_field_value },
];

impl BatchJobNotification {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "Endpoint");
        output = msgp::append_string(output, &self.endpoint);
        output = msgp::append_string(output, "Token");
        output = msgp::append_string(output, &self.token);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_JOB_NOTIFICATION_FIELDS)
    }

    fn decode_field_endpoint<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.endpoint, msgp::read_string_bytes), &["Endpoint"])
    }

    fn decode_field_token<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.token, msgp::read_string_bytes), &["Token"])
    }
}

const BATCH_JOB_NOTIFICATION_FIELDS: &[msgp::FieldDecoder<BatchJobNotification>] = &[
    msgp::FieldDecoder { name: "Endpoint", bit: 0, decode: BatchJobNotification::decode_field_endpoint },
    msgp::FieldDecoder { name: "Token", bit: 0, decode: BatchJobNotification::decode_field_token },
];

impl BatchJobRetry {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "Attempts");
        output = msgp::append_int(output, self.attempts as i64);
        output = msgp::append_string(output, "Delay");
        output = msgp::append_duration(output, self.delay as i64);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_JOB_RETRY_FIELDS)
    }

    fn decode_field_attempts<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.attempts, msgp::read_int_bytes), &["Attempts"])
    }

    fn decode_field_delay<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.delay, msgp::read_duration_bytes), &["Delay"])
    }
}

const BATCH_JOB_RETRY_FIELDS: &[msgp::FieldDecoder<BatchJobRetry>] = &[
    msgp::FieldDecoder { name: "Attempts", bit: 0, decode: BatchJobRetry::decode_field_attempts },
    msgp::FieldDecoder { name: "Delay", bit: 0, decode: BatchJobRetry::decode_field_delay },
];

impl BatchJobSize {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let output = bytes;
        msgp::append_int64(output, self.0 as i64)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.0, msgp::read_int64_bytes), &["BatchJobSize"])
    }
}

impl BatchJobSizeFilter {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "UpperBound");
        output = self.upper_bound.encode_msg(output);
        output = msgp::append_string(output, "LowerBound");
        output = self.lower_bound.encode_msg(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_JOB_SIZE_FILTER_FIELDS)
    }

    fn decode_field_upper_bound<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.upper_bound.unmarshal_msg(bytes), &["UpperBound"])
    }

    fn decode_field_lower_bound<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.lower_bound.unmarshal_msg(bytes), &["LowerBound"])
    }
}

const BATCH_JOB_SIZE_FILTER_FIELDS: &[msgp::FieldDecoder<BatchJobSizeFilter>] = &[
    msgp::FieldDecoder { name: "UpperBound", bit: 0, decode: BatchJobSizeFilter::decode_field_upper_bound },
    msgp::FieldDecoder { name: "LowerBound", bit: 0, decode: BatchJobSizeFilter::decode_field_lower_bound },
];

impl BatchJobSnowball {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 6);
        output = msgp::append_string(output, "Disable");
        output = msgp::append_option_with(output, self.disable.as_ref(), |output, value| msgp::append_bool(output, *value));
        output = msgp::append_string(output, "Batch");
        output = msgp::append_option_with(output, self.batch.as_ref(), |output, value| msgp::append_int(output, *value as i64));
        output = msgp::append_string(output, "InMemory");
        output = msgp::append_option_with(output, self.in_memory.as_ref(), |output, value| msgp::append_bool(output, *value));
        output = msgp::append_string(output, "Compress");
        output = msgp::append_option_with(output, self.compress.as_ref(), |output, value| msgp::append_bool(output, *value));
        output = msgp::append_string(output, "SmallerThan");
        output = msgp::append_option_with(output, self.smaller_than.as_ref(), |output, value| msgp::append_string(output, value));
        output = msgp::append_string(output, "SkipErrs");
        output = msgp::append_option_with(output, self.skip_errs.as_ref(), |output, value| msgp::append_bool(output, *value));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_JOB_SNOWBALL_FIELDS)
    }

    fn decode_field_disable<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.disable, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_bool_bytes)), &["Disable"])
    }

    fn decode_field_batch<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.batch, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_int_bytes)), &["Batch"])
    }

    fn decode_field_in_memory<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.in_memory, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_bool_bytes)), &["InMemory"])
    }

    fn decode_field_compress<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.compress, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_bool_bytes)), &["Compress"])
    }

    fn decode_field_smaller_than<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.smaller_than, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["SmallerThan"])
    }

    fn decode_field_skip_errs<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.skip_errs, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_bool_bytes)), &["SkipErrs"])
    }
}

const BATCH_JOB_SNOWBALL_FIELDS: &[msgp::FieldDecoder<BatchJobSnowball>] = &[
    msgp::FieldDecoder { name: "Disable", bit: 0, decode: BatchJobSnowball::decode_field_disable },
    msgp::FieldDecoder { name: "Batch", bit: 0, decode: BatchJobSnowball::decode_field_batch },
    msgp::FieldDecoder { name: "InMemory", bit: 0, decode: BatchJobSnowball::decode_field_in_memory },
    msgp::FieldDecoder { name: "Compress", bit: 0, decode: BatchJobSnowball::decode_field_compress },
    msgp::FieldDecoder { name: "SmallerThan", bit: 0, decode: BatchJobSnowball::decode_field_smaller_than },
    msgp::FieldDecoder { name: "SkipErrs", bit: 0, decode: BatchJobSnowball::decode_field_skip_errs },
];
