
// InvalidUploadIDKeyCombination - invalid upload id and key marker combination.
#[derive(Debug, Clone, Default)]
pub struct InvalidUploadIDKeyCombination {
    pub upload_id_marker: String,
    pub key_marker: String,
}

impl InvalidUploadIDKeyCombination {
pub fn error(&self) -> String {
        let invalid_upload_idkey_combination = self;
        format!("Invalid combination of uploadID marker '{}' and marker '{}'", invalid_upload_idkey_combination.upload_id_marker, invalid_upload_idkey_combination.key_marker)
    }
}

impl std::fmt::Display for InvalidUploadIDKeyCombination {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for InvalidUploadIDKeyCombination {}
