use parking_lot::Mutex as PMutex;
use crate::internal::s3select::jstream::errors::{DecoderError, ERR_MAX_DEPTH, ERR_SYNTAX, ERR_UNEXPECTED_EOF};
use crate::internal::s3select::jstream::scanner::{Scanner, new_scanner};
use crate::prelude::{Error, Result};
use std::sync::Arc;
use crate::internal::s3select::jstream::scratch::Scratch;
use std::io::Read;
use crossbeam_channel::{Receiver, Sender, bounded};
use std::sync::atomic::Ordering;
use crate::internal::s3select::jstream::decoder::kv::KV;
use crate::internal::s3select::jstream::decoder::kvs::KVS;
use crate::internal::s3select::jstream::decoder::decoder::Decoder;
use crate::internal::s3select::jstream::decoder::decoder_core::DecoderCore;

/// goMarshalValue appends the encoding/json encoding of v: float64 numbers are printed the way Go does
/// (`1`, not serde_json's `1.0`), everything else is delegated to serde_json.
pub(crate) fn go_marshal_value(value: &serde_json::Value, out: &mut Vec<u8>) {
    match value {
        serde_json::Value::String(state) => go_marshal_string(state, out),
        serde_json::Value::Number(n) if n.is_f64() => {
            out.extend_from_slice(crate::internal::s3select::json::json_float(n.as_f64().unwrap_or(0.0)).as_bytes());
        }
        serde_json::Value::Array(array) => {
            out.push(b'[');
            for (i, x) in array.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                go_marshal_value(x, out);
            }
            out.push(b']');
        }
        serde_json::Value::Object(map) => {
            out.push(b'{');
            for (i, (k, x)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                go_marshal_key(k, out);
                out.push(b':');
                go_marshal_value(x, out);
            }
            out.push(b'}');
        }
        other => out.extend_from_slice(other.to_string().as_bytes()),
    }
}

/// goMarshalKey writes the key of an object the way KVS.MarshalJSON does: `"` + key + `"`. Nothing is escaped there, but
/// json.Encoder compacts what a MarshalJSON returns with the HTML escaping on (`<`, `>`, `&`, U+2028, U+2029), and a key
/// that is not UTF-8 keeps its bytes.
pub(crate) fn go_marshal_key(key: &str, out: &mut Vec<u8>) {
    let mut quoted = Vec::new();
    go_marshal_string_keep_bytes(key, &mut quoted);
    match crate::internal::s3select::rawbytes::restore(&quoted) {
        Some(raw) => out.extend_from_slice(&raw),
        None => out.extend_from_slice(&quoted),
    }
}

/// goMarshalString appends the encoding/json encoding of a string with the HTML escaping json.Marshal and json.Encoder
/// apply by default: `<`, `>`, `&`, U+2028 and U+2029 become \u escapes (serde_json writes the other escapes alike).
pub(crate) fn go_marshal_string(state: &str, out: &mut Vec<u8>) {
    // an invalid byte is written as U+FFFD
    go_marshal_string_keep_bytes(&crate::internal::s3select::rawbytes::stand_ins_to_replacement(state), out);
}

// goMarshalString where the stand-ins of invalid bytes stay what they are
fn go_marshal_string_keep_bytes(state: &str, out: &mut Vec<u8>) {
    let plain = serde_json::to_string(state).unwrap_or_default();
    for character in plain.chars() {
        match character {
            '<' => out.extend_from_slice(b"\\u003c"),
            '>' => out.extend_from_slice(b"\\u003e"),
            '&' => out.extend_from_slice(b"\\u0026"),
            '\u{2028}' => out.extend_from_slice(b"\\u2028"),
            '\u{2029}' => out.extend_from_slice(b"\\u2029"),
            character => out.extend_from_slice(character.encode_utf8(&mut [0u8; 4]).as_bytes()),
        }
    }
}

/// The fields of a decoded JSON object, in the order of the input.
pub(crate) fn kvs_from_map(map: &serde_json::Map<std::string::String, serde_json::Value>) -> KVS {
    KVS(map.iter().map(|(k, value)| KV { key: k.clone(), value: value.clone() }).collect())
}

/// The record a decoded JSON value makes: the fields of an object; to be AWS S3 compatible Select for JSON outputs
/// non-object JSON as a single column value, i.e. a record with `_1` as key and the value as its value.
pub(crate) fn document_kvs(value: serde_json::Value) -> KVS {
    match value {
        serde_json::Value::Object(map) => kvs_from_map(&map),
        other => KVS(vec![KV { key: "_1".to_string(), value: other }]),
    }
}

pub(super) fn num_value(f: f64) -> serde_json::Value {
    match serde_json::Number::from_f64(f) {
        Some(n) => serde_json::Value::Number(n),
        None => serde_json::Value::Null,
    }
}

/// NewDecoder creates new Decoder to read the JSON values of the top level from the provider io.Reader.
pub fn new_decoder(reader: Box<dyn Read + Send>) -> Decoder {
    let (meta_tx, meta_rx) = bounded::<serde_json::Value>(128);
    let error = Arc::new(PMutex::new(None));
    let core = DecoderCore {
        scanner: new_scanner(reader),
        depth: 0,
        scratch: Scratch { data: vec![0u8; 1024], fill: 0 },
        meta_ch: meta_tx,
        err: error.clone(),
        line_no: 0,
        line_start: 0,
    };
    Decoder { core: Some(Box::new(core)), meta_ch: meta_rx, err: error }
}

/// utf16.DecodeRune
pub(super) fn utf16_decode_rune(r1: i32, r2: i32) -> i32 {
    if (0xd800..0xdc00).contains(&r1) && (0xdc00..0xe000).contains(&r2) {
        return (((r1 - 0xd800) << 10) | (r2 - 0xdc00)) + 0x10000;
    }
    0xFFFD
}
