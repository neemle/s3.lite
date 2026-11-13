//! Go `encoding/xml` output style on top of the quick-xml serde serializer (DOS-83).
//!
//! quick-xml writes `<X/>` for empty elements and escapes `"` `'` as `&quot;` `&apos;` and leaves tab, line feed and
//! carriage return alone. Go's encoding/xml always writes `<X></X>` and escapes `"` `'` `\t` `\n` `\r` as `&#34;`
//! `&#39;` `&#x9;` `&#xA;` `&#xD;`. The bytes end up in .minio.sys (bucket metadata), in Content-Length and in Go's
//! own re-parse of what we stored, so the writer rewrites quick-xml's output once, here, for every type.
use anyhow::{anyhow, Result};
use super::*;

/// Escape character data or an attribute value like Go's `xml.EscapeText`.
pub(super) fn go_escape_into(out: &mut String, c: char, xxml: bool) {
    match c {
        // github.com/minio/xxml: control characters 0x00..0x07 are written as numeric references, other characters outside the XML
        // character range become U+FFFD (the standard encoder does the latter for all of them, see `sanitize`).
        '\u{0}'..='\u{7}' if xxml => out.push_str(&format!("&#x{:X};", c as u32)),
        '"' => out.push_str("&#34;"),
        '\'' => out.push_str("&#39;"),
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '\t' => out.push_str("&#x9;"),
        '\n' => out.push_str("&#xA;"),
        '\r' => out.push_str("&#xD;"),
        c if xxml && !(('\u{20}'..='\u{D7FF}').contains(&c) || ('\u{E000}'..='\u{FFFD}').contains(&c) || c >= '\u{10000}') => out.push('\u{FFFD}'),
        c => out.push(c),
    }
}

/// The bytes a Go string holds for a Rust String made by msgp::GoStringFromBytes (invalid bytes escaped as U+FDD0 followed by
/// U+F700+byte, a genuine U+FDD0 doubled). Same algorithm as net_textproto::HeaderValueBytes; shims do not depend on each other.
fn go_string_bytes(s: &str) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(s.len());
    let mut it = s.chars().peekable();
    let mut buf = [0u8; 4];
    while let Some(c) = it.next() {
        if c != '\u{FDD0}' {
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        match it.peek().copied() {
            Some(n) if n == '\u{FDD0}' => {
                it.next();
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
            Some(n) if (0xF780..=0xF7FF).contains(&(n as u32)) => {
                it.next();
                out.push((n as u32 - 0xF700) as u8);
            }
            _ => out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes()),
        }
    }
    out
}

/// A Go string may hold bytes that are not UTF-8 (user metadata); a Rust `String` carries those as U+FDD0 escapes
/// (msgp::GoStringFromBytes). Go's encoder writes U+FFFD for every invalid byte, so do the same.
fn go_invalid_bytes_to_fffd(raw: &str) -> String {
    let bytes = go_string_bytes(raw);
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let chunk = &bytes[i..(i + 4).min(bytes.len())];
        let valid = match std::str::from_utf8(chunk) {
            Ok(s) => s,
            Err(e) => std::str::from_utf8(&chunk[..e.valid_up_to()]).unwrap_or(""),
        };
        match valid.chars().next() {
            Some(c) => {
                out.push(c);
                i += c.len_utf8();
            }
            None => {
                out.push('\u{FFFD}');
                i += 1;
            }
        }
    }
    out
}

/// Decode the entities quick-xml (or an earlier GoStyle pass) wrote and re-escape the text Go style.
fn go_escape_text(out: &mut String, raw: &str, xxml: bool) {
    let fixed;
    let raw = if raw.contains('\u{FDD0}') {
        fixed = go_invalid_bytes_to_fffd(raw);
        fixed.as_str()
    } else {
        raw
    };
    let mut rest = raw;
    while let Some(i) = rest.find('&') {
        for c in rest[..i].chars() {
            go_escape_into(out, c, xxml);
        }
        let tail = &rest[i..];
        let semi = match tail.find(';') {
            Some(s) if s <= 12 => s,
            _ => {
                go_escape_into(out, '&', xxml);
                rest = &tail[1..];
                continue;
            }
        };
        let ent = &tail[1..semi];
        let decoded = match ent {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => ent
                .strip_prefix("#x")
                .or_else(|| ent.strip_prefix("#X"))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse::<u32>().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                go_escape_into(out, c, xxml);
                rest = &tail[semi + 1..];
            }
            None => {
                go_escape_into(out, '&', xxml);
                rest = &tail[1..];
            }
        }
    }
    for c in rest.chars() {
        go_escape_into(out, c, xxml);
    }
}

/// GoStyle rewrites an XML document produced by quick-xml into the byte form Go's encoding/xml produces:
/// `<X/>` becomes `<X></X>` and character data / attribute values are escaped like `xml.EscapeText`.
/// It is idempotent and leaves declarations, comments and CDATA sections untouched.
pub fn GoStyle(s: &str) -> String {
    go_style(s, false)
}

/// GoStyleX is GoStyle for the minio xxml encoder (ListObjects responses): control characters are escaped differently.
pub fn GoStyleX(s: &str) -> String {
    go_style(s, true)
}

fn go_style(s: &str, xxml: bool) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 8);
    let mut i = 0usize;
    while i < b.len() {
        if b[i] != b'<' {
            let j = s[i..].find('<').map(|p| i + p).unwrap_or(b.len());
            go_escape_text(&mut out, &s[i..j], xxml);
            i = j;
            continue;
        }
        // Declarations, processing instructions, comments, CDATA: copy through.
        if s[i..].starts_with("<?") || s[i..].starts_with("<!") {
            let end = if s[i..].starts_with("<![CDATA[") {
                s[i..].find("]]>").map(|p| i + p + 3)
            } else if s[i..].starts_with("<!--") {
                s[i..].find("-->").map(|p| i + p + 3)
            } else {
                s[i..].find('>').map(|p| i + p + 1)
            }
            .unwrap_or(b.len());
            out.push_str(&s[i..end]);
            i = end;
            continue;
        }
        // End tag.
        if s[i..].starts_with("</") {
            let end = s[i..].find('>').map(|p| i + p + 1).unwrap_or(b.len());
            out.push_str(&s[i..end]);
            i = end;
            continue;
        }
        // Start tag: name, attributes, optional self closing slash.
        let mut j = i + 1;
        while j < b.len() && !matches!(b[j], b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>') {
            j += 1;
        }
        let name = &s[i + 1..j];
        out.push('<');
        out.push_str(name);
        let mut self_closing = false;
        while j < b.len() {
            match b[j] {
                b'>' => {
                    j += 1;
                    break;
                }
                b'/' if j + 1 < b.len() && b[j + 1] == b'>' => {
                    self_closing = true;
                    j += 2;
                    break;
                }
                q @ (b'"' | b'\'') => {
                    let close = s[j + 1..].find(q as char).map(|p| j + 1 + p).unwrap_or(b.len());
                    out.push('"');
                    go_escape_text(&mut out, &s[j + 1..close], xxml);
                    out.push('"');
                    j = (close + 1).min(b.len());
                }
                _ => {
                    // Attribute names, `=` and separating blanks: copy one char (multi byte safe).
                    let ch = s[j..].chars().next().unwrap();
                    out.push(ch);
                    j += ch.len_utf8();
                }
            }
        }
        out.push('>');
        if self_closing {
            out.push_str("</");
            out.push_str(name);
            out.push('>');
        }
        i = j;
    }
    out
}

/// MarshalWithRoot is Marshal for a value whose root element name differs from the type's serde name
/// (Go's `XMLName` / `xml.StartElement` name).
pub fn MarshalWithRoot<T: serde::Serialize + ?Sized>(root: &str, v: &T) -> Result<Vec<u8>> {
    let s = quick_xml::se::to_string_with_root(root, v).map_err(|e| anyhow!("xml: {}", e))?;
    Ok(sanitize(GoStyle(&s)).into_bytes())
}

#[cfg(test)]
mod go_style_tests {
    use super::*;

    #[test]
    fn empty_elements_become_pairs() {
        assert_eq!(GoStyle("<a><b/><c x=\"1\"/></a>"), "<a><b></b><c x=\"1\"></c></a>");
        assert_eq!(GoStyle("<a/>"), "<a></a>");
    }

    #[test]
    fn escaping_matches_go() {
        assert_eq!(GoStyle("<a>&quot;&apos;&amp;&lt;&gt;\t\n\r</a>"), "<a>&#34;&#39;&amp;&lt;&gt;&#x9;&#xA;&#xD;</a>");
        assert_eq!(GoStyle("<a v=\"&quot;x&apos;\n\"/>"), "<a v=\"&#34;x&#39;&#xA;\"></a>");
        let once = GoStyle("<a>&quot;\u{e9}&#x9;</a>");
        assert_eq!(GoStyle(&once), once);
        assert_eq!(once, "<a>&#34;\u{e9}&#x9;</a>");
    }

    #[test]
    fn invalid_utf8_bytes_become_replacement_characters() {
        // Go writes U+FFFD for every invalid byte (x-amz-meta values listed with metadata=true)
        // the bytes ff fe 'a' e2 82 c3 a9 as the escaped String the server holds (U+FDD0, U+F700+byte; c3 a9 is a valid e-acute)
        let v = "\u{FDD0}\u{F7FF}\u{FDD0}\u{F7FE}a\u{FDD0}\u{F7E2}\u{FDD0}\u{F782}\u{e9}";
        assert_eq!(GoStyle(&format!("<a>{}</a>", v)), "<a>\u{FFFD}\u{FFFD}a\u{FFFD}\u{FFFD}\u{e9}</a>");
    }

    #[test]
    fn declaration_and_cdata_untouched() {
        assert_eq!(GoStyle("<?xml version=\"1.0\"?><a><![CDATA[<b/>\"]]></a>"), "<?xml version=\"1.0\"?><a><![CDATA[<b/>\"]]></a>");
    }
}
