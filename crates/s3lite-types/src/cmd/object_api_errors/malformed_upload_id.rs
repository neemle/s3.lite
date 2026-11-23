
// Multipart related errors.

// MalformedUploadID malformed upload id.
#[derive(Debug, Clone, Default)]
pub struct MalformedUploadID {
    pub upload_id: String,
}

impl MalformedUploadID {
pub fn error(&self) -> String {
        let malformed_upload_id = self;
        "Malformed upload id ".to_string() + &malformed_upload_id.upload_id
    }
}

impl std::fmt::Display for MalformedUploadID {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for MalformedUploadID {}
