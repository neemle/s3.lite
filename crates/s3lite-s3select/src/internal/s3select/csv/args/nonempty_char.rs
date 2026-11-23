use anyhow::anyhow;
use crate::prelude::Result;
use serde::Deserialize;
use crate::internal::s3select::xmldecode::{Decoder, Token, XmlErr};

// the new value when it is present and not empty, otherwise `destination` keeps what it has
pub(super) fn set_if_nonempty(destination: &mut String, value: Option<String>) {
    if let Some(text) = value
        && !text.is_empty()
    {
        *destination = text;
    }
}

// the first character of the text when there is one, otherwise `destination` keeps what it has
pub(super) fn set_first_char(destination: &mut char, text: Option<&str>) {
    if let Some(first) = text.and_then(|text| text.chars().next()) {
        *destination = first;
    }
}

// a single-character option: empty text selects `empty`, more than one character is an error naming `what`
pub(super) fn single_char_or(text: &str, empty: char, what: &str) -> Result<char> {
    let mut characters = text.chars();
    match (characters.next(), characters.next()) {
        (None, _) => Ok(empty),
        (Some(single), None) => Ok(single),
        (Some(_), Some(_)) => Err(anyhow!("unsupported {what} '{text}'")),
    }
}

// serde based decoding (used through the restore request decoder; mirrors the token stream decoding above).
// goBool - encoding/xml's bool decoding checked for its syntax: empty text is false, anything else goes through
// strconv.ParseBool
pub(super) fn go_bool<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<(), D::Error> {
    Option::<String>::deserialize(deserializer).and_then(|text| match text.unwrap_or_default().trim() {
        "" | "0" | "f" | "F" | "FALSE" | "false" | "False" | "1" | "t" | "T" | "TRUE" | "true" | "True" => Ok(()),
        other => Err(<D::Error as serde::de::Error>::custom(format!("strconv.ParseBool: parsing {other:?}: invalid syntax"))),
    })
}
