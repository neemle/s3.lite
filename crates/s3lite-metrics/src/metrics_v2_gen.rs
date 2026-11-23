//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/metrics-v2_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]



use base64::Engine as _;
use s3lite_service_core::cmd::MetricName;
use anyhow::Result;
pub fn metric_name_marshal_msg(value: &MetricName, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let output = bytes;
    Ok(msgp::append_string(output, value))
}

pub fn metric_name_unmarshal_msg<'a>(value: &mut MetricName, bytes: &'a [u8]) -> Result<&'a [u8]> {
    msgp::wrap(msgp::read_value_into(bytes, value, msgp::read_string_bytes), &["MetricName"])
}






