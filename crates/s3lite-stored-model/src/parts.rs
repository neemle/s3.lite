#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Parts {
    pub numbers: Vec<i64>,
    pub etags: Option<Vec<Vec<u8>>>,
    pub stored_sizes: Vec<i64>,
    pub client_sizes: Option<Vec<i64>>,
    pub indexes: Option<Vec<Vec<u8>>>,
}
