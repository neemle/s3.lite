use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Upload {
    pub key: String,
    pub parts: BTreeMap<u32, Vec<u8>>,
    pub content_type: String,
}
