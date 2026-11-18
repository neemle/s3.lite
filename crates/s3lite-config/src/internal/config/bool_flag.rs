//! PORT OF go-src/internal/config/bool-flag.go (91 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

/// BoolFlag - wrapper bool type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BoolFlag(pub bool);

impl BoolFlag {
    /// String - returns string of BoolFlag.
    pub fn string(&self) -> String {
        if self.0 {
            return "on".to_string();
        }

        "off".to_string()
    }

    /// MarshalJSON - converts BoolFlag into JSON data.
    pub fn marshal_json(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&self.string())?)
    }

    /// UnmarshalJSON - parses given data into BoolFlag.
    pub fn unmarshal_json(&mut self, data: &[u8]) -> Result<()> {
        let text: String = serde_json::from_slice(data)?;
        if text == "" {
            // Empty string is treated as valid.
            *self = BoolFlag(true);
        } else {
            let flag = parse_bool_flag(&text)?;
            *self = flag;
        }

        Ok(())
    }
}

impl std::fmt::Display for BoolFlag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}

impl Serialize for BoolFlag {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.string())
    }
}

impl<'de> Deserialize<'de> for BoolFlag {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        if text == "" {
            // Empty string is treated as valid.
            return Ok(BoolFlag(true));
        }
        parse_bool_flag(&text).map_err(serde::de::Error::custom)
    }
}

/// FormatBool prints stringified version of boolean.
pub fn format_bool(flag: bool) -> String {
    if flag {
        return "on".to_string();
    }
    "off".to_string()
}

/// ParseBool returns the boolean value represented by the string.
/// It accepts 1, t, T, TRUE, true, True, 0, f, F, FALSE, false, False.
/// Any other value returns an error.
pub fn parse_bool(str: &str) -> Result<bool> {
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
pub fn parse_bool_flag(text: &str) -> Result<BoolFlag> {
    let flag = parse_bool(text)?;
    Ok(BoolFlag(flag))
}
