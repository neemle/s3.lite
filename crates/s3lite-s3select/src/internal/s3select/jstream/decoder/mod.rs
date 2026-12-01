//! PORT OF go-src/internal/s3select/jstream/decoder.go (675 lines)

#![warn(unused_must_use)]

mod kv;
mod kvs;
mod go_marshal;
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
pub(crate) use go_marshal::{document_kvs, go_marshal_string, go_marshal_value, kvs_from_map};
pub use go_marshal::new_decoder;
pub use decoder::Decoder;
pub(crate) use decoder_core::DecoderCore;

