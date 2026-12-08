//! JSON encoding with the byte-level conventions of `encoding/json`.
//!
//! `serde_json` and the reference agree on everything the persisted and admin/IAM documents use (field order
//! follows the struct, compact output, `\u00XX` control escapes) except one rule: the reference escapes `<`, `>`,
//! `&`, U+2028 and U+2029 inside strings by default (`SetEscapeHTML(true)`). Files that the reference servers
//! also read and write (format.json, bucket metadata, IAM records, admin payloads) are pinned by golden tests, so
//! every document that crosses that boundary is encoded through [`to_vec`]; everything else uses `serde_json`
//! directly.
#![warn(unused_must_use)]
use serde::Serialize;

/// Formatter that writes strings the way the reference's encoder does with HTML escaping on.
struct HtmlSafe;

impl serde_json::ser::Formatter for HtmlSafe {
    fn write_string_fragment<W: ?Sized + std::io::Write>(&mut self, writer: &mut W, fragment: &str) -> std::io::Result<()> {
        let mut start = 0;
        for (i, character) in fragment.char_indices() {
            let esc = match character {
                '<' => "\\u003c",
                '>' => "\\u003e",
                '&' => "\\u0026",
                '\u{2028}' => "\\u2028",
                '\u{2029}' => "\\u2029",
                _ => continue,
            };
            writer.write_all(fragment[start..i].as_bytes())?;
            writer.write_all(esc.as_bytes())?;
            start = i + character.len_utf8();
        }
        writer.write_all(fragment[start..].as_bytes())
    }
}

/// `json.Marshal`: compact JSON with the reference's HTML escaping.
pub fn to_vec<T: Serialize + ?Sized>(value: &T) -> serde_json::Result<Vec<u8>> {
    let mut buffer = Vec::new();
    to_writer(&mut buffer, value)?;
    Ok(buffer)
}

/// Like [`to_vec`] into any writer.
pub fn to_writer<W: std::io::Write, T: Serialize + ?Sized>(writer: W, value: &T) -> serde_json::Result<()> {
    let mut ser = serde_json::Serializer::with_formatter(writer, HtmlSafe);
    value.serialize(&mut ser)
}

/// `json.Unmarshal`: like `serde_json::from_slice`, with the reference's text for truncated input (the legacy
/// format.json vectors pin it: `unexpected end of JSON input`).
pub fn from_slice<T: serde::de::DeserializeOwned>(data: &[u8]) -> anyhow::Result<T> {
    serde_json::from_slice(data).map_err(|error| {
        if error.is_eof() { anyhow::anyhow!("unexpected end of JSON input") } else { error.into() }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_incomplete_escaped_string_returns_the_writers_error() {
        use serde_json::ser::Formatter;

        let mut output = [0; 32];
        for capacity in [0, 2] {
            let available = &mut output[..capacity];
            let error = HtmlSafe.write_string_fragment(&mut &mut *available, "a<b").unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::WriteZero);
        }
        HtmlSafe.write_string_fragment(&mut &mut output[..], "a<>&\u{2028}\u{2029}b").unwrap();
        assert_eq!(&output, b"a\\u003c\\u003e\\u0026\\u2028\\u2029b");
    }

    #[test]
    fn a_document_with_unrepresentable_map_keys_returns_a_serialization_error() {
        let mut value = std::collections::BTreeMap::new();
        assert_eq!(to_vec(&value).unwrap(), b"{}");
        value.insert(("deployment", "endpoint"), "peer metadata");
        assert_eq!(to_vec(&value).unwrap_err().to_string(), "key must be a string");
    }

    #[test]
    fn escapes_like_the_reference() {
        let value = serde_json::json!({"a": "<b>&\u{2028}\u{2029}", "c": [1, 2], "d": {}});
        let text = String::from_utf8(to_vec(&value).unwrap()).unwrap();
        assert_eq!(text, concat!(r#"{"a":"#, r#""\u003cb\u003e\u0026\u2028\u2029""#, r#","c":[1,2],"d":{}}"#));
    }
}
