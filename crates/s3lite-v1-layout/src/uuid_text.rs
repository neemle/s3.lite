use uuid::Uuid;

/// The text of a UUID in paths and records: 36 characters, lower case, hyphenated.
pub(crate) fn write(bytes: [u8; 16]) -> String {
    Uuid::from_bytes(bytes).hyphenated().to_string()
}

pub(crate) fn read(text: &str) -> Option<[u8; 16]> {
    if text.len() != 36 || text.bytes().any(|byte| byte.is_ascii_uppercase()) {
        return None;
    }
    Uuid::try_parse(text).ok().map(Uuid::into_bytes)
}

/// Hyphenated, 32 digits, braced or `urn:uuid:`, in any letter case.
pub(crate) fn any_form(text: &str) -> Option<[u8; 16]> {
    let lower = text.to_ascii_lowercase();
    Uuid::try_parse(&lower).ok().map(Uuid::into_bytes)
}
