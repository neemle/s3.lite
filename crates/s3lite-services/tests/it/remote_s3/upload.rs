use std::collections::BTreeMap;

pub(super) struct Upload {
    pub(super) key: String,
    pub(super) parts: BTreeMap<u32, Vec<u8>>,
    pub(super) headers: Vec<(String, String)>,
}
