use base64::Engine as _;
pub fn serialize<S: serde::Serializer>(value: &Vec<u8>, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    serializer.serialize_str(&base64::engine::general_purpose::STANDARD.encode(value))
}
pub fn deserialize<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Vec<u8>, D::Error> {
    use serde::Deserialize;
    let text: Option<String> = Option::deserialize(deserializer)?;
    match text {
        None => Ok(Vec::new()),
        Some(text) => base64::engine::general_purpose::STANDARD.decode(text.as_bytes()).map_err(serde::de::Error::custom),
    }
}
