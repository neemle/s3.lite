//! Header values the way the handlers read and write them: a value is any byte sequence on the wire and a string in the code
//! (`s3lite_msgp::wire_string_from_bytes` keeps every byte, a plain text is unchanged), a name matches without regard to case.
//! `http::HeaderMap` itself reads only visible ASCII as text, which user metadata is not.
use http::{HeaderMap, HeaderName, HeaderValue};
use std::collections::HashMap;
use s3lite_msgp::{wire_string_from_bytes, wire_string_to_bytes};

/// The first value of the header ("" when it is absent).
pub fn get(headers: &HeaderMap, name: &str) -> String {
    headers.get(name).map(|header_value| wire_string_from_bytes(header_value.as_bytes())).unwrap_or_default()
}

/// All values of the header in the order they were added.
pub fn values(headers: &HeaderMap, name: &str) -> Vec<String> {
    headers.get_all(name).iter().map(|header_value| wire_string_from_bytes(header_value.as_bytes())).collect()
}

fn entry(name: &str, value: &str) -> Option<(HeaderName, HeaderValue)> {
    let name = HeaderName::from_bytes(name.as_bytes()).ok()?;
    Some((name, HeaderValue::from_bytes(&wire_string_to_bytes(value)).ok()?))
}

/// Makes `value` the only value of the header (a name or value HTTP cannot carry is left out).
pub fn set(headers: &mut HeaderMap, name: impl AsRef<str>, value: impl AsRef<str>) {
    if let Some((name, value)) = entry(name.as_ref(), value.as_ref()) {
        headers.insert(name, value);
    }
}

/// Appends a value to the header (a name or value HTTP cannot carry is left out).
pub fn add(headers: &mut HeaderMap, name: impl AsRef<str>, value: impl AsRef<str>) {
    if let Some((name, value)) = entry(name.as_ref(), value.as_ref()) {
        headers.append(name, value);
    }
}

/// The headers as `http.Header` held them: names in their canonical spelling (`X-Amz-Meta-Key`), one entry per name with all
/// its values as the reference strings. For the code that matches or reports the names themselves (condition keys, user
/// metadata).
pub type WireMap = HashMap<String, Vec<String>>;

/// The headers as a [`WireMap`].
pub fn wire_map(headers: &HeaderMap) -> WireMap {
    let mut out = WireMap::with_capacity(headers.keys_len());
    for (name, value) in headers {
        out.entry(canonical_key(name.as_str())).or_default().push(wire_string_from_bytes(value.as_bytes()));
    }
    out
}

/// The first value of a name in a [`WireMap`] ("" when it is absent).
pub fn wire_get(map: &WireMap, name: &str) -> String {
    map.get(&canonical_key(name)).and_then(|values| values.first()).cloned().unwrap_or_default()
}

/// All values of a name in a [`WireMap`], if it has the name.
pub fn wire_values<'a>(map: &'a WireMap, name: &str) -> Option<&'a Vec<String>> {
    map.get(&canonical_key(name))
}

/// Does the [`WireMap`] have the name?
pub fn wire_has(map: &WireMap, name: &str) -> bool {
    map.contains_key(&canonical_key(name))
}

/// Removes a name from a [`WireMap`].
pub fn wire_remove(map: &mut WireMap, name: &str) {
    map.remove(&canonical_key(name));
}

/// The spelling of a header name in `textproto.CanonicalMIMEHeaderKey`: `Content-Type`, `X-Amz-Meta-Key` (a name with a byte
/// a header cannot hold is returned as it is).
pub fn canonical_key(text: &str) -> String {
    let token = |byte: u8| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte);
    if !text.bytes().all(token) {
        return text.to_string();
    }
    let mut upper = true;
    text.chars()
        .map(|character| {
            let out = if upper { character.to_ascii_uppercase() } else { character.to_ascii_lowercase() };
            upper = character == '-';
            out
        })
        .collect()
}

#[cfg(test)]
mod tests;
