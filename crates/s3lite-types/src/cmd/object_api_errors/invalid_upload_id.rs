
// InvalidUploadID invalid upload id.
#[derive(Debug, Clone, Default)]
pub struct InvalidUploadID {
    pub bucket: String,
    pub object: String,
    pub upload_id: String,
}

impl InvalidUploadID {
pub fn error(&self) -> String {
        let invalid_upload_id = self;
        "Invalid upload id ".to_string() + &invalid_upload_id.upload_id
    }
}

impl std::fmt::Display for InvalidUploadID {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for InvalidUploadID {}
