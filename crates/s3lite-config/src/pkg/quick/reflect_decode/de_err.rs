use serde::de;

/// The error of the decoder: the final message (the reference's text for type errors).
#[derive(Debug)]
pub(crate) struct DeErr(pub String);

impl std::fmt::Display for DeErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DeErr {}

impl de::Error for DeErr {
    fn custom<T: std::fmt::Display>(message: T) -> DeErr {
        DeErr(message.to_string())
    }
}
