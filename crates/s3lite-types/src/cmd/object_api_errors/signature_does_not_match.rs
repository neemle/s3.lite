
// SignatureDoesNotMatch - when content md5 does not match with what was sent from client.
#[derive(Debug, Clone, Default)]
pub struct SignatureDoesNotMatch {}

impl SignatureDoesNotMatch {
pub fn error(&self) -> String {
        "The request signature we calculated does not match the signature you provided. Check your key and signing method.".to_string()
    }
}

impl std::fmt::Display for SignatureDoesNotMatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for SignatureDoesNotMatch {}
