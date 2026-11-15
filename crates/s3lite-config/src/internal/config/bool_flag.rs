//! PORT OF go-src/internal/config/bool-flag.go (91 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

/// BoolFlag - wrapper bool type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BoolFlag(pub bool);

impl BoolFlag {
    /// String - returns string of BoolFlag.
    pub fn String(&self) -> String {
        if self.0 {
            return "on".to_string();
        }

        "off".to_string()
    }

    /// MarshalJSON - converts BoolFlag into JSON data.
    pub fn MarshalJSON(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&self.String())?)
    }

    /// UnmarshalJSON - parses given data into BoolFlag.
    pub fn UnmarshalJSON(&mut self, data: &[u8]) -> Result<()> {
        let s: String = serde_json::from_slice(data)?;
        if s == "" {
            // Empty string is treated as valid.
            *self = BoolFlag(true);
        } else {
            let b = ParseBoolFlag(&s)?;
            *self = b;
        }

        Ok(())
    }
}

impl std::fmt::Display for BoolFlag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.String())
    }
}

impl Serialize for BoolFlag {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.String())
    }
}

impl<'de> Deserialize<'de> for BoolFlag {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        if s == "" {
            // Empty string is treated as valid.
            return Ok(BoolFlag(true));
        }
        ParseBoolFlag(&s).map_err(serde::de::Error::custom)
    }
}

/// FormatBool prints stringified version of boolean.
pub fn FormatBool(b: bool) -> String {
    if b {
        return "on".to_string();
    }
    "off".to_string()
}

/// ParseBool returns the boolean value represented by the string.
/// It accepts 1, t, T, TRUE, true, True, 0, f, F, FALSE, false, False.
/// Any other value returns an error.
pub fn ParseBool(str: &str) -> Result<bool> {
    match str {
        "1" | "t" | "T" | "true" | "TRUE" | "True" | "on" | "ON" | "On" => return Ok(true),
        "0" | "f" | "F" | "false" | "FALSE" | "False" | "off" | "OFF" | "Off" => return Ok(false),
        _ => {}
    }
    if str.eq_ignore_ascii_case("enabled") {
        return Ok(true);
    }
    if str.eq_ignore_ascii_case("disabled") {
        return Ok(false);
    }
    // strconv.ErrSyntax = "invalid syntax"
    Err(anyhow!("ParseBool: parsing '{}': invalid syntax", str))
}

/// ParseBoolFlag - parses string into BoolFlag.
pub fn ParseBoolFlag(s: &str) -> Result<BoolFlag> {
    let b = ParseBool(s)?;
    Ok(BoolFlag(b))
}
