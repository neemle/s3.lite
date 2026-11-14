//! vendor shim `base64` (owner: G1) -- Go `encoding/base64` over the `base64` crate.
//!
//! The crate's own API is re-exported as well (`engine`, `Engine`, `prelude`) because some ported
//! files import this module under the name `base64` and use `base64::engine::general_purpose::STANDARD`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

pub use ::base64::alphabet;
pub use ::base64::engine;
pub use ::base64::prelude;
pub use ::base64::Engine;

/// base64.CorruptInputError: illegal base64 data at input byte N.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CorruptInputError(pub i64);

impl std::fmt::Display for CorruptInputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "illegal base64 data at input byte {}", self.0)
    }
}
impl std::error::Error for CorruptInputError {}

pub const StdPadding: char = '=';
pub const NoPadding: Option<char> = None;

/// base64.Encoding (the Go type carries an alphabet and a padding char).
#[derive(Clone, Copy, Debug)]
pub struct Encoding {
    url: bool,
    pad: bool,
    strict: bool,
}

pub static StdEncoding: Encoding = Encoding { url: false, pad: true, strict: false };
pub static URLEncoding: Encoding = Encoding { url: true, pad: true, strict: false };
pub static RawStdEncoding: Encoding = Encoding { url: false, pad: false, strict: false };
pub static RawURLEncoding: Encoding = Encoding { url: true, pad: false, strict: false };

impl Encoding {
    /// Strict creates a new encoding identical to enc except with strict decoding enabled.
    pub fn Strict(&self) -> Encoding {
        Encoding { strict: true, ..*self }
    }

    /// WithPadding creates a new encoding identical to enc except with a specified padding character,
    /// or NoPadding to disable padding (only '=' is supported as padding char here).
    pub fn WithPadding(&self, padding: Option<char>) -> Encoding {
        Encoding { pad: padding.is_some(), ..*self }
    }

    fn engine(&self) -> &'static dyn DynEngine {
        match (self.url, self.pad) {
            (false, true) => &STD_PAD,
            (false, false) => &STD_RAW,
            (true, true) => &URL_PAD,
            (true, false) => &URL_RAW,
        }
    }

    /// EncodeToString returns the base64 encoding of src.
    pub fn EncodeToString(&self, src: &[u8]) -> String {
        self.engine().enc(src)
    }

    /// AppendEncode appends the base64 encoded src to dst and returns the extended buffer.
    pub fn AppendEncode(&self, mut dst: Vec<u8>, src: &[u8]) -> Vec<u8> {
        dst.extend_from_slice(self.EncodeToString(src).as_bytes());
        dst
    }

    /// Encode encodes src using the encoding enc, writing EncodedLen(len(src)) bytes to dst.
    pub fn Encode(&self, dst: &mut [u8], src: &[u8]) {
        let s = self.EncodeToString(src);
        dst[..s.len()].copy_from_slice(s.as_bytes());
    }

    /// DecodeString returns the bytes represented by the base64 string s.
    pub fn DecodeString(&self, s: &str) -> Result<Vec<u8>> {
        // Go's decoder ignores '\r' and '\n' characters.
        let cleaned: String = if s.contains('\n') || s.contains('\r') {
            s.chars().filter(|c| *c != '\n' && *c != '\r').collect()
        } else {
            s.to_string()
        };
        self.engine().dec(cleaned.as_bytes(), self.strict).map_err(|off| CorruptInputError(off as i64).into())
    }

    /// AppendDecode appends the base64 decoded src to dst and returns the extended buffer.
    pub fn AppendDecode(&self, mut dst: Vec<u8>, src: &[u8]) -> Result<Vec<u8>> {
        let s = std::str::from_utf8(src).map_err(|e| CorruptInputError(e.valid_up_to() as i64))?;
        dst.extend_from_slice(&self.DecodeString(s)?);
        Ok(dst)
    }

    /// Decode decodes src using the encoding enc. It writes at most DecodedLen(len(src)) bytes to dst
    /// and returns the number of bytes written.
    pub fn Decode(&self, dst: &mut [u8], src: &[u8]) -> Result<usize> {
        let s = std::str::from_utf8(src).map_err(|e| CorruptInputError(e.valid_up_to() as i64))?;
        let v = self.DecodeString(s)?;
        dst[..v.len()].copy_from_slice(&v);
        Ok(v.len())
    }

    /// EncodedLen returns the length in bytes of the base64 encoding of an input buffer of length n.
    pub fn EncodedLen(&self, n: usize) -> usize {
        if !self.pad {
            return n / 3 * 4 + (n % 3 * 8 + 5) / 6; // minimum # chars at 6 bits per char
        }
        (n + 2) / 3 * 4 // minimum # 4-char quanta, 3 bytes each
    }

    /// DecodedLen returns the maximum length in bytes of the decoded data corresponding to n bytes of base64-encoded data.
    pub fn DecodedLen(&self, n: usize) -> usize {
        if !self.pad {
            return n * 6 / 8; // Unpadded data may end with partial block of 2-3 characters.
        }
        n / 4 * 3 // Padded base64 should always be a multiple of 4 characters in length.
    }
}

/// Object-safe shim over the four crate engines.
trait DynEngine: Sync {
    fn enc(&self, src: &[u8]) -> String;
    /// Err(offset) on corrupt input
    fn dec(&self, src: &[u8], strict: bool) -> std::result::Result<Vec<u8>, usize>;
}

struct Eng(::base64::engine::GeneralPurpose);

impl DynEngine for Eng {
    fn enc(&self, src: &[u8]) -> String {
        ::base64::Engine::encode(&self.0, src)
    }
    fn dec(&self, src: &[u8], strict: bool) -> std::result::Result<Vec<u8>, usize> {
        ::base64::Engine::decode(&self.0, src).map_err(|e| match e {
            ::base64::DecodeError::InvalidByte(off, _) => off,
            ::base64::DecodeError::InvalidLength(n) => n,
            ::base64::DecodeError::InvalidLastSymbol(off, _) => off,
            ::base64::DecodeError::InvalidPadding => src.len(),
        })
    }
}

static STD_PAD: Eng = Eng(::base64::engine::general_purpose::STANDARD);
static STD_RAW: Eng = Eng(::base64::engine::general_purpose::STANDARD_NO_PAD);
static URL_PAD: Eng = Eng(::base64::engine::general_purpose::URL_SAFE);
static URL_RAW: Eng = Eng(::base64::engine::general_purpose::URL_SAFE_NO_PAD);

/// base64.NewEncoding(alphabet) -- only the standard and URL alphabets are supported.
pub fn NewEncoding(encoder: &str) -> Encoding {
    // TODO(port): arbitrary 64-char alphabets
    let url = encoder.contains('-') && encoder.contains('_');
    Encoding { url, pad: true, strict: false }
}
