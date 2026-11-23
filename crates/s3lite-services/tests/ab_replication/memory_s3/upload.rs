use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Upload {
    pub(super) parts: BTreeMap<u32, Vec<u8>>,
    pub(super) content_type: String,
    pub(super) headers: Vec<(String, String)>,
}
