//! PORT OF go-src/internal/s3select/jstream/decoder.go (675 lines)

#![warn(unused_must_use)]

mod kv;
mod kvs;
mod wire_marshal;
mod decoder;
mod decoder_core;
mod decoder_core_object_number;
mod any_value;
mod string_state;
mod constants;

#[cfg(test)]
mod stream_tests;

pub use kv::KV;
pub use kvs::KVS;
pub(crate) use wire_marshal::{document_kvs, wire_marshal_string, wire_marshal_value, kvs_from_map};
pub use wire_marshal::new_decoder;
pub use decoder::Decoder;
pub(crate) use decoder_core::DecoderCore;

