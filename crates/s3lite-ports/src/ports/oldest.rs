use s3lite_stored_model::{Journal, MetadataError};

/// Reads a version record of the oldest form: the text of an `xl.json`, which a drive that is laid out the way the first
/// servers laid it out still holds. Only a reader exists; nothing is ever written in that form.
pub trait OldestFormat: Send + Sync {
    /// The journal that holds the one legacy version the text describes, under the null version identity. With
    /// `converted` its data directory is the converted one, as a write that keeps the object makes it; without, it is
    /// what the text says. Text that does not parse, or describes no valid object, is `MetadataError::Corrupt`.
    fn convert(&self, text: &[u8], converted: bool) -> Result<Journal, MetadataError>;
}
