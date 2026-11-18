//! Go `encoding/xml` output style on top of the quick-xml serde serializer.
//!
//! quick-xml writes `<X/>` for empty elements and escapes `"` `'` as `&quot;` `&apos;` and leaves tab, line feed and
//! carriage return alone. Go's encoding/xml always writes `<X></X>` and escapes `"` `'` `\t` `\n` `\r` as `&#34;`
//! `&#39;` `&#x9;` `&#xA;` `&#xD;`. The bytes end up in .minio.sys (bucket metadata), in Content-Length and in Go's
//! own re-parse of what we stored, so the writer rewrites quick-xml's output once, here, for every type.

/// Rewrite a quick-xml document into the byte form Go's encoding/xml produces: `<X/>` becomes `<X></X>` and character
/// data and attribute values are escaped like `xml.EscapeText`. Idempotent; declarations, comments and CDATA stay.
pub fn go_style(text: &str) -> String {
    rewrite(text, false)
}

/// [`go_style`] for the s3.lite xxml encoder (ListObjects responses): control characters are escaped differently.
pub fn go_style_lenient(text: &str) -> String {
    rewrite(text, true)
}

/// Escape one character like `xml.EscapeText`. In lenient mode the control characters 0x00..0x07 become numeric
/// references and other characters outside the XML range U+FFFD (the standard path sanitises the whole text later).
fn escape_into(out: &mut String, character: char, lenient: bool) {
    match character {
        '\u{0}'..='\u{7}' if lenient => out.push_str(&format!("&#x{:X};", character as u32)),
        '"' => out.push_str("&#34;"),
        '\'' => out.push_str("&#39;"),
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '\t' => out.push_str("&#x9;"),
        '\n' => out.push_str("&#xA;"),
        '\r' => out.push_str("&#xD;"),
        character if lenient && !in_xml_range(character) => out.push('\u{FFFD}'),
        character => out.push(character),
    }
}

fn in_xml_range(character: char) -> bool {
    matches!(character, '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}') || character >= '\u{10000}'
}

/// The bytes a Go string holds for a Rust String made by `msgp::GoStringFromBytes` (invalid bytes escaped as U+FDD0
/// followed by U+F700+byte, a genuine U+FDD0 doubled).
fn go_string_bytes(text: &str) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(text.len());
    let mut it = text.chars().peekable();
    let mut buffer = [0u8; 4];
    while let Some(character) = it.next() {
        match (character, it.peek().copied()) {
            ('\u{FDD0}', Some(n)) if (0xF780..=0xF7FF).contains(&(n as u32)) => {
                it.next();
                out.push((n as u32 - 0xF700) as u8);
            }
            ('\u{FDD0}', Some('\u{FDD0}')) => {
                it.next();
                out.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
            }
            _ => out.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes()),
        }
    }
    out
}

/// A Go string may hold bytes that are not UTF-8 (user metadata); a Rust `String` carries those as U+FDD0 escapes.
/// Go's encoder writes U+FFFD for every invalid byte, so do the same.
fn invalid_bytes_to_fffd(raw: &str) -> String {
    let bytes = go_string_bytes(raw);
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let chunk = &bytes[i..(i + 4).min(bytes.len())];
        let valid = std::str::from_utf8(chunk).unwrap_or_else(|error| std::str::from_utf8(&chunk[..error.valid_up_to()]).unwrap_or(""));
        let first = valid.chars().next();
        out.push(first.unwrap_or('\u{FFFD}'));
        i += first.map_or(1, char::len_utf8);
    }
    out
}

fn decode_entity(ent: &str) -> Option<char> {
    match ent {
        "lt" => Some('<'),
        "gt" => Some('>'),
        "amp" => Some('&'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => ent
            .strip_prefix("#x")
            .or_else(|| ent.strip_prefix("#X"))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .or_else(|| ent.strip_prefix('#').and_then(|digits| digits.parse::<u32>().ok()))
            .and_then(char::from_u32),
    }
}

/// Decode the entities quick-xml (or an earlier pass) wrote and re-escape the text Go style.
fn escape_text(out: &mut String, raw: &str, lenient: bool) {
    let fixed;
    let mut rest = if raw.contains('\u{FDD0}') {
        fixed = invalid_bytes_to_fffd(raw);
        fixed.as_str()
    } else {
        raw
    };
    while let Some(i) = rest.find('&') {
        rest[..i].chars().for_each(|character| escape_into(out, character, lenient));
        let tail = &rest[i..];
        let entity = tail.find(';').filter(|position| *position <= 12).and_then(|position| decode_entity(&tail[1..position]).map(|character| (character, position)));
        match entity {
            Some((character, semi)) => {
                escape_into(out, character, lenient);
                rest = &tail[semi + 1..];
            }
            None => {
                escape_into(out, '&', lenient);
                rest = &tail[1..];
            }
        }
    }
    rest.chars().for_each(|character| escape_into(out, character, lenient));
}

/// The end (exclusive) of the markup that starts at `i`: `needle` closes it, the end of input ends it too.
fn end_after(text: &str, i: usize, needle: &str) -> usize {
    text[i..].find(needle).map_or(text.len(), |offset| i + offset + needle.len())
}

/// Declarations, processing instructions, comments and CDATA sections are copied through.
fn copy_declaration(text: &str, i: usize, out: &mut String) -> usize {
    let tail = &text[i..];
    let end = if tail.starts_with("<![CDATA[") {
        end_after(text, i, "]]>")
    } else if tail.starts_with("<!--") {
        end_after(text, i, "-->")
    } else {
        end_after(text, i, ">")
    };
    out.push_str(&text[i..end]);
    end
}

/// A start tag: the name, the attributes with escaped values, the optional self closing slash (written as a pair).
fn rewrite_start_tag(text: &str, i: usize, out: &mut String, lenient: bool) -> usize {
    let bytes = text.as_bytes();
    let is_end = |byte: u8| matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>');
    let name_end = (i + 1..bytes.len()).find(|&j| is_end(bytes[j])).unwrap_or(bytes.len());
    let name = &text[i + 1..name_end];
    out.push('<');
    out.push_str(name);
    let (end, self_closing) = rewrite_attributes(text, name_end, out, lenient);
    out.push('>');
    if self_closing {
        out.push_str(&format!("</{}>", name));
    }
    end
}

/// The attributes up to the end of the tag; returns the position after it and whether it was `/>`.
fn rewrite_attributes(text: &str, mut j: usize, out: &mut String, lenient: bool) -> (usize, bool) {
    let bytes = text.as_bytes();
    while j < bytes.len() {
        match bytes[j] {
            b'>' => return (j + 1, false),
            b'/' if bytes.get(j + 1) == Some(&b'>') => return (j + 2, true),
            quote @ (b'"' | b'\'') => j = rewrite_attr_value(text, j, quote as char, out, lenient),
            _ => {
                let ch = text[j..].chars().next().unwrap_or('>');
                out.push(ch);
                j += ch.len_utf8();
            }
        }
    }
    (j, false)
}

fn rewrite_attr_value(text: &str, j: usize, quote: char, out: &mut String, lenient: bool) -> usize {
    let close = text[j + 1..].find(quote).map_or(text.len(), |offset| j + 1 + offset);
    out.push('"');
    escape_text(out, &text[j + 1..close], lenient);
    out.push('"');
    (close + 1).min(text.len())
}

fn rewrite(text: &str, lenient: bool) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    let mut i = 0usize;
    while i < text.len() {
        let tail = &text[i..];
        i = if !tail.starts_with('<') {
            let j = tail.find('<').map_or(text.len(), |offset| i + offset);
            escape_text(&mut out, &text[i..j], lenient);
            j
        } else if tail.starts_with("<?") || tail.starts_with("<!") {
            copy_declaration(text, i, &mut out)
        } else if tail.starts_with("</") {
            let end = end_after(text, i, ">");
            out.push_str(&text[i..end]);
            end
        } else {
            rewrite_start_tag(text, i, &mut out, lenient)
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_elements_become_pairs() {
        assert_eq!(go_style("<a><b/><c x=\"1\"/></a>"), "<a><b></b><c x=\"1\"></c></a>");
        assert_eq!(go_style("<a/>"), "<a></a>");
    }

    #[test]
    fn escaping_matches_go() {
        assert_eq!(go_style("<a>&quot;&apos;&amp;&lt;&gt;\t\n\r</a>"), "<a>&#34;&#39;&amp;&lt;&gt;&#x9;&#xA;&#xD;</a>");
        assert_eq!(go_style("<a v=\"&quot;x&apos;\n\"/>"), "<a v=\"&#34;x&#39;&#xA;\"></a>");
        let once = go_style("<a>&quot;\u{e9}&#x9;</a>");
        assert_eq!(go_style(&once), once);
        assert_eq!(once, "<a>&#34;\u{e9}&#x9;</a>");
    }

    #[test]
    fn invalid_utf8_bytes_become_replacement_characters() {
        // the bytes ff fe 'a' e2 82 c3 a9 as the escaped String the server holds (U+FDD0, U+F700+byte; c3 a9 is e-acute)
        let text = "\u{FDD0}\u{F7FF}\u{FDD0}\u{F7FE}a\u{FDD0}\u{F7E2}\u{FDD0}\u{F782}\u{e9}";
        assert_eq!(go_style(&format!("<a>{}</a>", text)), "<a>\u{FFFD}\u{FFFD}a\u{FFFD}\u{FFFD}\u{e9}</a>");
    }

    #[test]
    fn declaration_and_cdata_untouched() {
        let doc = "<?xml version=\"1.0\"?><a><![CDATA[<b/>\"]]></a>";
        assert_eq!(go_style(doc), doc);
    }

    #[test]
    fn lenient_control_characters() {
        assert_eq!(go_style_lenient("<a>\u{1}x\u{b}</a>"), "<a>&#x1;x\u{FFFD}</a>");
    }
}
