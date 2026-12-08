//! `encoding/xml` output style on top of the quick-xml serde serializer.
//!
//! quick-xml writes `<X/>` for empty elements and escapes `"` `'` as `&quot;` `&apos;` and leaves tab, line feed and
//! carriage return alone. encoding/xml always writes `<X></X>` and escapes `"` `'` `\t` `\n` `\r` as `&#34;` `&#39;`
//! `&#x9;` `&#xA;` `&#xD;`. The bytes end up in .<vendor>.sys (bucket metadata), in Content-Length and in the
//! reference's own re-parse of what we stored, so the writer rewrites quick-xml's output once, here, for every type.
//!
//! The input is always quick-xml serializer output: every `<`, `>` and `&` inside character data and attribute values
//! is already an entity, so a `>` ends a tag, a `/>` ends an empty element and the entities are matched by their text
//! (`&amp;quot;` is the text `&quot;` and never contains the entity `&quot;`).

/// The characters an XML 1.0 document may hold (tab, line feed and carriage return are escaped before this applies).
fn in_xml_range(character: char) -> bool {
    matches!(character, '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..)
}

/// The bytes a string holds for a Rust String made by `msgp::wire_string_from_bytes` (invalid bytes escaped as U+FDD0
/// followed by U+F700+byte, a genuine U+FDD0 doubled).
fn wire_string_bytes(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    let mut buffer = [0u8; 4];
    while let Some(character) = characters.next() {
        match (character, characters.peek().copied()) {
            ('\u{FDD0}', Some(next)) if (0xF780..=0xF7FF).contains(&(next as u32)) => {
                characters.next();
                bytes.push((next as u32 - 0xF700) as u8);
            }
            ('\u{FDD0}', Some('\u{FDD0}')) => {
                characters.next();
                bytes.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
            }
            _ => bytes.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes()),
        }
    }
    bytes
}

/// A string may hold bytes that are not UTF-8 (user metadata); a Rust `String` carries those as U+FDD0 escapes.
/// The reference's encoder writes U+FFFD for every invalid byte, so do the same.
fn invalid_bytes_to_replacement(text: &str) -> String {
    let bytes = wire_string_bytes(text);
    let mut out = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        out.push_str(chunk.valid());
        out.extend(chunk.invalid().iter().map(|_| '\u{FFFD}'));
    }
    out
}

/// The escapes of character data and attribute values that cannot be confused with markup: quick-xml's `&quot;` `&apos;`
/// and the numeric references for tab, line feed and carriage return, plus the raw `'` and white space it leaves alone.
fn escape_like_the_reference(xml: &str) -> String {
    xml.replace("&quot;", "&#34;")
        .replace("&apos;", "&#39;")
        .replace("&#9;", "&#x9;")
        .replace("&#10;", "&#xA;")
        .replace("&#13;", "&#xD;")
        .replace('\'', "&#39;")
        .replace('\t', "&#x9;")
        .replace('\n', "&#xA;")
        .replace('\r', "&#xD;")
}

/// `<X a="1"/>` becomes `<X a="1"></X>`, and the raw `"` of character data (the only place it is not markup) is escaped.
fn rewrite_markup(xml: &str) -> String {
    let mut segments = xml.split('<');
    let mut out = String::with_capacity(xml.len() + xml.len() / 8);
    out.push_str(&escape_quotes(segments.next().unwrap_or_default()));
    for segment in segments {
        let (tag, text) = segment.split_once('>').unwrap_or((segment, ""));
        out.push('<');
        match tag.strip_suffix('/') {
            Some(open) => {
                let name = open.split(' ').next().unwrap_or(open);
                out.push_str(&format!("{open}></{name}>"));
            }
            None => out.push_str(&format!("{tag}>")),
        }
        out.push_str(&escape_quotes(text));
    }
    out
}

fn escape_quotes(text: &str) -> String {
    text.replace('"', "&#34;")
}

/// Rewrite a quick-xml document into the byte form encoding/xml produces: invalid bytes and the characters XML 1.0 does
/// not allow become U+FFFD, `<X/>` becomes `<X></X>` and character data and attribute values are escaped like
/// `xml.EscapeText`.
pub(crate) fn restyle(xml: &str) -> String {
    let escaped = escape_like_the_reference(&invalid_bytes_to_replacement(xml));
    rewrite_markup(&escaped).chars().map(|character| if in_xml_range(character) { character } else { '\u{FFFD}' }).collect()
}
