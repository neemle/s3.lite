use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Find {
    pub(super) offset: i64,
    pub(super) compressed: i64,
    pub(super) uncompressed: i64,
}
