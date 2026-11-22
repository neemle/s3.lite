//! Items lowered out of `cmd/encryption_v1/part_04_impl_object_info` so that the crates form a DAG (services split, phase A).



use crate::cmd::ConfigState;
use std::collections::HashMap;
use crate::cmd::ObjectMetaDecryptFn;
use s3lite_ports::cmd::ObjectMetaEncryptFn;
use anyhow::Result;
#[async_trait::async_trait]
pub trait ObjectInfoMetaCrypt {
    fn metadata_decrypter(&self, config: &'static ConfigState, headers: &::http::HeaderMap) -> ObjectMetaDecryptFn;
    async fn decrypt_parts_checksums(&mut self, config: &'static ConfigState, headers: &::http::HeaderMap);
    async fn decrypt_checksum(&self, config: &'static ConfigState, headers: &::http::HeaderMap) -> Result<Vec<u8>>;
    async fn metadata_encrypt_fn(&self, config: &ConfigState, headers: &::http::HeaderMap) -> Result<Option<ObjectMetaEncryptFn>>;
    async fn decrypt_checksums(&self, config: &'static ConfigState, part: i32, headers: &::http::HeaderMap) -> (Option<HashMap<String, String>>, bool);
}
