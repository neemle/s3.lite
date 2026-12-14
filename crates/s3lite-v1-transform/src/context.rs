//! The context of the key management service (node 3B section 1) and the cleaned object path.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use s3lite_stored_model::{KmsContext, ObjectAddress, SseKind, TransformError};
use std::fmt::Write;

/// The bucket and object name as one cleaned path; `None` where `..` climbs above the start.
pub(crate) fn path(bucket: &str, object: &str) -> Option<String> {
    let mut kept: Vec<&str> = Vec::new();
    for element in bucket.split('/').chain(object.split('/')) {
        match element {
            "" | "." => {}
            ".." => {
                kept.pop()?;
            }
            name => kept.push(name),
        }
    }
    Some(kept.join("/"))
}

/// `None` where the service is not asked, or where no key can be sealed to the address.
pub(crate) fn asked(kind: SseKind, client: &KmsContext, address: ObjectAddress<'_>) -> Option<KmsContext> {
    let mut context = match kind {
        SseKind::Customer => return None,
        SseKind::Managed => KmsContext::new(),
        SseKind::Kms => client.clone(),
    };
    let path = path(address.bucket, address.object)?;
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

/// The context entry of a version: base64 of a JSON object of texts.
pub(crate) fn parse(stored: &[u8]) -> Result<KmsContext, TransformError> {
    let decoded = STANDARD.decode(stored).ok();
    decoded
        .and_then(|json| serde_json::from_slice(&json).ok())
        .ok_or(TransformError::Damaged("context"))
}
