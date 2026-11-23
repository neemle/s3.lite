
/// What the fake transport saw of one request.
#[derive(Debug, Clone)]
pub(super) struct Seen {
    pub(super) method: String,
    pub(super) url: String,
    pub(super) auth: Option<String>,
    pub(super) stamp: Option<String>,
    pub(super) body: Vec<u8>,
    pub(super) content_length: i64,
}
