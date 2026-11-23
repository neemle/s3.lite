
#[derive(Clone, Default)]
pub(crate) struct Stored {
    pub data: Vec<u8>,
    pub content_type: String,
    pub meta: Vec<(String, String)>,
}
