use crate::signer;

/// A streaming PUT ready to be sent: the signed request and how its body is produced.
pub(super) struct PumpJob {
    pub(super) url: String,
    pub(super) headers: Vec<(String, String)>,
    pub(super) content_length: i64,
    pub(super) size: i64,
    pub(super) chunker: Option<signer::StreamingChunker>,
}
