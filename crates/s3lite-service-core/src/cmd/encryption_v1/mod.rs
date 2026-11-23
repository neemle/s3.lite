//! PORT OF go-src/cmd/encryption-v1.go (1240 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod tests;

mod decrypt_sse;
mod decrypt_meta;
mod single_sealed_objects;
mod rotate_key_request;
mod object_info_impls;
mod host_decrypter;

pub use decrypt_sse::{
    decrypt_e_tag, decrypt_e_tags, decrypt_object_info, decrypt_object_meta_no_header,
    encrypt_request, parse_sse_customer_request, rotate_key, set_encryption_metadata,
};
pub use rotate_key_request::RotateKeyRequest;
pub use host_decrypter::HostDecrypter;
pub use s3lite_types::reloc::misc::kms_key_id_from_metadata;
pub use s3lite_ports::cmd::engine_vocab::ObjectMetaEncryptFn;

