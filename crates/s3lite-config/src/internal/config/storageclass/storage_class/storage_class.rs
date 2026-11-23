use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use crate::internal::config;
use std::sync::LazyLock;
use crate::pkg::env;
use crate::internal::config::storageclass::storage_class::constants::SCHEME_PREFIX;
use crate::internal::config::storageclass::storage_class::validate_parity::parse_storage_class;

// StorageClass - holds storage class information
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct StorageClass {
    pub parity: i32,
}

// text (de)serialization of the storage class: "EC:<parity>", empty without parity
impl Serialize for StorageClass {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.string())
    }
}

impl<'de> Deserialize<'de> for StorageClass {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        String::deserialize(deserializer).and_then(|text| {
            if text.is_empty() {
                return Ok(StorageClass::default());
            }
            parse_storage_class(&text).map_err(serde::de::Error::custom)
        })
    }
}

impl StorageClass {
pub fn string(&self) -> String {
        if self.parity != 0 {
            return format!("{}:{}", SCHEME_PREFIX, self.parity);
        }
        String::new()
    }
}
