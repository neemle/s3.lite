//! JSON encoding with the byte-level conventions of Go's `encoding/json`.
//!
//! `serde_json` and Go agree on everything the persisted and admin/IAM documents use (field order follows the
//! struct, compact output, `\u00XX` control escapes) except one rule: Go escapes `<`, `>`, `&`, U+2028 and U+2029
//! inside strings by default (`SetEscapeHTML(true)`). Files that Go servers also read and write (format.json,
//! bucket metadata, IAM records, admin payloads) are pinned by golden tests, so every document that crosses that
//! boundary is encoded through [`to_vec`]; everything else uses `serde_json` directly.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use serde::Serialize;

/// Formatter that writes strings the way Go's encoder does with HTML escaping on.
struct HtmlSafe;

impl serde_json::ser::Formatter for HtmlSafe {
    fn write_string_fragment<W: ?Sized + std::io::Write>(&mut self, writer: &mut W, fragment: &str) -> std::io::Result<()> {
        let mut start = 0;
        for (i, c) in fragment.char_indices() {
            let esc = match c {
                '<' => "\\u003c",
                '>' => "\\u003e",
                '&' => "\\u0026",
                '\u{2028}' => "\\u2028",
                '\u{2029}' => "\\u2029",
                _ => continue,
            };
            writer.write_all(fragment[start..i].as_bytes())?;
            writer.write_all(esc.as_bytes())?;
            start = i + c.len_utf8();
        }
        writer.write_all(fragment[start..].as_bytes())
    }
}

/// `json.Marshal`: compact JSON with Go's HTML escaping.
pub fn to_vec<T: Serialize + ?Sized>(v: &T) -> serde_json::Result<Vec<u8>> {
    let mut buf = Vec::new();
    to_writer(&mut buf, v)?;
    Ok(buf)
}

/// Like [`to_vec`] into any writer.
pub fn to_writer<W: std::io::Write, T: Serialize + ?Sized>(w: W, v: &T) -> serde_json::Result<()> {
    let mut ser = serde_json::Serializer::with_formatter(w, HtmlSafe);
    v.serialize(&mut ser)
}

/// `json.Encoder.Encode`: [`to_vec`] followed by a newline.
pub fn to_line<T: Serialize + ?Sized>(v: &T) -> serde_json::Result<Vec<u8>> {
    let mut buf = to_vec(v)?;
    buf.push(b'\n');
    Ok(buf)
}

/// `json.Unmarshal`: like `serde_json::from_slice`, with Go's text for truncated input (the legacy format.json
/// vectors pin it: `unexpected end of JSON input`).
pub fn from_slice<T: serde::de::DeserializeOwned>(data: &[u8]) -> anyhow::Result<T> {
    serde_json::from_slice(data).map_err(|e| {
        if e.is_eof() { anyhow::anyhow!("unexpected end of JSON input") } else { e.into() }
    })
}

/// `json.NewEncoder(w).Encode(v)` on an HTTP response: one document plus newline, written in full.
pub fn encode_to(w: &mut dyn s3lite_gostd::vendor::net_http::ResponseWriter, v: &(impl Serialize + ?Sized)) -> anyhow::Result<()> {
    let b = to_line(v)?;
    let mut off = 0;
    while off < b.len() {
        let n = w.Write(&b[off..])?;
        anyhow::ensure!(n > 0, "short write");
        off += n;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_like_go() {
        let v = serde_json::json!({"a": "<b>&\u{2028}\u{2029}", "c": [1, 2], "d": {}});
        let s = String::from_utf8(to_vec(&v).unwrap()).unwrap();
        assert_eq!(s, concat!(r#"{"a":"#, r#""\u003cb\u003e\u0026\u2028\u2029""#, r#","c":[1,2],"d":{}}"#));
        assert_eq!(to_line(&"x").unwrap(), b"\"x\"\n");
    }
}
