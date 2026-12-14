//! The context of the key management service (node 3B section 1) and the cleaned object path.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use s3lite_stored_model::{KmsContext, ObjectAddress, SseKind, TransformError};
use std::fmt::Write;

/// The bucket and object name, those that are not empty, as one lexically cleaned path.
pub(crate) fn path(bucket: &str, object: &str) -> String {
    let given: Vec<&str> = [bucket, object].into_iter().filter(|name| !name.is_empty()).collect();
    if given.is_empty() {
        return String::new();
    }
    cleaned(&given.join("/"))
}

/// Empty and `.` elements go, `..` takes the element before it; one with nothing before it stays unless the path
/// starts at the root. A path that cleans to nothing is `.`.
fn cleaned(path: &str) -> String {
    let rooted = path.starts_with('/');
    let mut kept: Vec<&str> = Vec::new();
    for element in path.split('/') {
        match element {
            "" | "." => {}
            ".." => climb(&mut kept, rooted),
            name => kept.push(name),
        }
    }
    let joined = kept.join("/");
    match (rooted, joined.is_empty()) {
        (true, _) => format!("/{joined}"),
        (false, true) => ".".to_string(),
        (false, false) => joined,
    }
}

fn climb(kept: &mut Vec<&str>, rooted: bool) {
    if kept.last().is_some_and(|last| *last != "..") {
        kept.pop();
    } else if !rooted {
        kept.push("..");
    }
}

/// `None` where the service is not asked.
pub(crate) fn asked(kind: SseKind, client: &KmsContext, address: ObjectAddress<'_>) -> Option<KmsContext> {
    let mut context = match kind {
        SseKind::Customer => return None,
        SseKind::Managed => KmsContext::new(),
        SseKind::Kms => client.clone(),
    };
    let path = path(address.bucket, address.object);
    context.entry(address.bucket.to_string()).or_insert(path);
    Some(context)
}

/// The canonical JSON object: names in byte order, no white space.
pub(crate) fn bytes(context: &KmsContext) -> Vec<u8> {
    let entries: Vec<String> = context
        .iter()
        .map(|(name, value)| format!("{}:{}", quoted(name), quoted(value)))
        .collect();
    format!("{{{}}}", entries.join(",")).into_bytes()
}

fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for letter in text.chars() {
        match letter {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' | '>' | '&' | '\u{2028}' | '\u{2029}' | '\0'..='\u{1f}' => {
                write!(out, "\\u{:04x}", u32::from(letter)).expect("a text takes any text");
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// The context entry of a version: base64 of a JSON object of texts, or of `null` for none.
pub(crate) fn parse(stored: &[u8]) -> Result<Option<KmsContext>, TransformError> {
    let decoded = STANDARD.decode(stored).ok();
    decoded
        .and_then(|json| serde_json::from_slice(&json).ok())
        .ok_or(TransformError::Damaged("context"))
}
