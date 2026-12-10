use anyhow::{Result, anyhow};
use crate::pkg::ldapv3::error_fold::{decode_ber_value, hex_byte, trim_dn_padding};
use crate::pkg::ldapv3::{AttributeTypeAndValue, DN, RelativeDN};
use crate::pkg::ldapv3::dn_parser::DnParser;

// pushUnescapedChar - a character that is not an escape character goes to the builder as is (a few must be escaped).
pub(super) fn push_unescaped_char(character: char, builder: &mut Vec<u8>) -> Result<()> {
    match character {
        '"' | ';' | '<' | '>' => return Err(anyhow!("got unescaped character: '{}'", character)),
        '\0' => return Err(anyhow!("got unescaped NULL character")),
        _ => {}
    }
    let mut buffer = [0u8; 4];
    builder.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
    Ok(())
}

// decodeEscape - the escape sequence at s[i] (a backslash) goes to the builder, returns the number of runes it took.
pub(super) fn decode_escape(characters: &[char], i: usize, builder: &mut Vec<u8>) -> Result<usize> {
    // If the escape character is the last character, it's a corrupted escaped character
    if i + 1 >= characters.len() {
        let all: String = characters.iter().collect();
        return Err(anyhow!("got corrupted escaped character: '{}'", all));
    }
    // If the escaped character is a special character, just add it to the builder and continue
    if matches!(characters[i + 1], ' ' | '"' | '#' | '+' | ',' | ';' | '<' | '=' | '>' | '\\') {
        let mut buffer = [0u8; 4];
        builder.extend_from_slice(characters[i + 1].encode_utf8(&mut buffer).as_bytes());
        return Ok(2);
    }
    // Otherwise it should be a hex-encoded character of the form \XX
    if i + 2 >= characters.len() {
        return Err(anyhow!("failed to decode escaped character: encoding/hex: invalid byte: {}", characters[i + 1]));
    }
    let xx: String = characters[i + 1..i + 3].iter().collect();
    let xx = xx.as_bytes();
    if xx.len() != 2 {
        return Err(anyhow!("failed to decode escaped character: invalid byte: {}", String::from_utf8_lossy(xx)));
    }
    builder.push(hex_byte(xx[0], xx[1]).map_err(|error| anyhow!("failed to decode escaped character: {}", error))?);
    Ok(3)
}

// decodeString: remove leading and trailing spaces and unescape (ldap v3.4.15).
pub(crate) fn decode_string(str_: &str) -> Result<String> {
    let characters: Vec<char> = trim_dn_padding(str_, |character| character == ' ').chars().collect();
    let mut builder: Vec<u8> = Vec::new();
    let mut i = 0usize;
    while i < characters.len() {
        if characters[i] == '\\' {
            i += decode_escape(&characters, i, &mut builder)?;
        } else {
            push_unescaped_char(characters[i], &mut builder)?;
            i += 1;
        }
    }
    Ok(String::from_utf8_lossy(&builder).into_owned())
}

pub(crate) fn set_value(text: &str) -> Result<String> {
    if text.len() > 0 && text.as_bytes()[0] == b'#' {
        decode_ber_value(&text[1..])
    } else {
        decode_string(text)
    }
}

/// ParseDN returns a distinguishedName or an error (ldap v3.4.15, RFC 4514).
pub fn parse_dn(str_: &str) -> Result<DN> {
    if str_.trim_matches(|character: char| character.is_whitespace()).is_empty() {
        return Ok(DN::default());
    }
    let mut parser = DnParser {
        src: str_,
        dn: DN::default(),
        rdn: RelativeDN::default(),
        attr: AttributeTypeAndValue::default(),
        escaping: false,
        start_pos: 0,
    };
    for (i, &byte) in str_.as_bytes().iter().enumerate() {
        parser.feed(i, byte)?;
    }
    parser.finish()
}
