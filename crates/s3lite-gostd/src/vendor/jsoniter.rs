//! vendor shim `jsoniter` (owner: G3) -- stand-in for github.com/json-iterator/go.
//! `ConfigCompatibleWithStandardLibrary` behaves like encoding/json, see `super::json`.
//!
//! Call-site conflict: `cfg.Unmarshal(data, &mut v)` and `let v: T = cfg.Unmarshal(data)?` both
//! occur; `Unmarshal` is the returning form and `UnmarshalInto` the out-parameter form.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use super::json;
use super::xml::ByteSink;
use serde::de::DeserializeOwned;

/// API is a frozen jsoniter configuration.
#[derive(Debug, Clone, Copy, Default)]
pub struct API {
    pub escapeHTML: bool,
    pub sortMapKeys: bool,
}

pub type Config = API;

pub static ConfigCompatibleWithStandardLibrary: API = API { escapeHTML: true, sortMapKeys: true };
pub static ConfigDefault: API = API { escapeHTML: true, sortMapKeys: false };
pub static ConfigFastest: API = API { escapeHTML: false, sortMapKeys: false };

/// RegisterAny makes values of type T usable with MarshalAny/UnmarshalAny (see `json::RegisterAny`).
pub fn RegisterAny<T: serde::Serialize + DeserializeOwned + Send + Sync + 'static>() {
    json::RegisterAny::<T>()
}

impl API {
    pub fn Froze(&self) -> API {
        *self
    }

    pub fn Marshal<T: serde::Serialize + ?Sized>(&self, v: &T) -> Result<Vec<u8>> {
        json::Marshal(v)
    }

    pub fn MarshalToString<T: serde::Serialize + ?Sized>(&self, v: &T) -> Result<String> {
        Ok(String::from_utf8(json::Marshal(v)?)?)
    }

    pub fn MarshalIndent<T: serde::Serialize + ?Sized>(&self, v: &T, prefix: &str, indent: &str) -> Result<Vec<u8>> {
        json::MarshalIndent(v, prefix, indent)
    }

    pub fn Unmarshal<T: DeserializeOwned>(&self, data: &[u8]) -> Result<T> {
        json::Unmarshal(data)
    }

    pub fn UnmarshalInto<T: DeserializeOwned>(&self, data: &[u8], v: &mut T) -> Result<()> {
        json::UnmarshalInto(data, v)
    }

    pub fn UnmarshalFromString<T: DeserializeOwned>(&self, s: &str) -> Result<T> {
        json::Unmarshal(s.as_bytes())
    }

    pub fn Valid(&self, data: &[u8]) -> bool {
        json::Valid(data)
    }

    pub fn NewEncoder<W: ByteSink>(&self, w: W) -> json::Encoder<W> {
        let mut e = json::NewEncoder(w);
        e.SetEscapeHTML(self.escapeHTML);
        e
    }

    pub fn NewDecoder<'a, R: std::io::Read + 'a>(&self, r: R) -> json::Decoder<'a> {
        json::NewDecoder(r)
    }
}

pub fn Marshal<T: serde::Serialize + ?Sized>(v: &T) -> Result<Vec<u8>> {
    ConfigDefault.Marshal(v)
}

pub fn Unmarshal<T: DeserializeOwned>(data: &[u8]) -> Result<T> {
    ConfigDefault.Unmarshal(data)
}

/// MarshalAny marshals a dynamically typed value (see `json::RegisterAny`).
pub fn MarshalAny(item: &(dyn std::any::Any + Send + Sync)) -> Result<Vec<u8>> {
    json::MarshalAny(item)
}

/// UnmarshalAny unmarshals into a dynamically typed value (see `json::RegisterAny`).
pub fn UnmarshalAny(data: &[u8], item: &mut (dyn std::any::Any + Send + Sync)) -> Result<()> {
    json::UnmarshalAny(data, item)
}
