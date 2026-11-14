//! vendor shim `uuid` (owner: G3) -- stand-in for github.com/google/uuid.
//! Thin layer over the `uuid` crate; most callers use `::uuid::Uuid` directly (re-exported here
//! so `uuid::Uuid` also resolves when `crate::vendor::uuid` is imported under the name `uuid`).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

pub use ::uuid::Uuid;

/// uuid.Nil
pub const Nil: Uuid = Uuid::nil();

/// uuid.UUID is [16]byte in Go.
pub type UUID = [u8; 16];

/// uuid.Parse - accepts the 36 char form, `urn:uuid:` prefix, `{...}` and the 32 hex digit form.
/// Returns the raw 16 bytes (Go's `uuid.UUID` is `[16]byte`).
pub fn Parse(s: &str) -> Result<[u8; 16]> {
    // google/uuid error texts: a length outside the four accepted forms, a wrong "urn:uuid:" prefix, anything else
    match s.len() {
        36 | 38 | 32 => {}
        45 => {
            if !s.get(..9).map_or(false, |p| p.eq_ignore_ascii_case("urn:uuid:")) {
                return Err(anyhow!("invalid urn prefix: {:?}", s.get(..9).unwrap_or(s)));
            }
        }
        n => return Err(anyhow!("invalid UUID length: {}", n)),
    }
    match Uuid::parse_str(s) {
        Ok(u) => Ok(*u.as_bytes()),
        Err(_) => Err(anyhow!("invalid UUID format")),
    }
}

/// uuid.ParseBytes
pub fn ParseBytes(b: &[u8]) -> Result<[u8; 16]> {
    match std::str::from_utf8(b) {
        Ok(s) => Parse(s),
        Err(_) => Err(anyhow!("invalid UUID length: {}", b.len())),
    }
}

/// uuid.MustParse - panics on error.
pub fn MustParse(s: &str) -> [u8; 16] {
    match Parse(s) {
        Ok(u) => u,
        Err(e) => panic!("uuid: Parse({}): {}", s, e),
    }
}

/// uuid.Validate
pub fn Validate(s: &str) -> Result<()> {
    Parse(s).map(|_| ())
}

/// uuid.New (random, version 4)
pub fn New() -> [u8; 16] {
    *Uuid::new_v4().as_bytes()
}

/// uuid.NewString
pub fn NewString() -> String {
    Uuid::new_v4().to_string()
}

/// uuid.NewRandom
pub fn NewRandom() -> Result<[u8; 16]> {
    Ok(New())
}

/// uuid.NewV7
pub fn NewV7() -> Result<[u8; 16]> {
    Ok(*Uuid::now_v7().as_bytes())
}

/// UUID.String()
pub fn String(u: &[u8; 16]) -> String {
    Uuid::from_bytes(*u).to_string()
}

/// uuid.FromBytes
pub fn FromBytes(b: &[u8]) -> Result<[u8; 16]> {
    match <[u8; 16]>::try_from(b) {
        Ok(a) => Ok(a),
        Err(_) => Err(anyhow!("invalid UUID (got {} bytes)", b.len())),
    }
}
