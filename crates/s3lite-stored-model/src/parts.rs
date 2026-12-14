#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parts {
    pub numbers: Vec<i64>,
    pub etags: Option<Vec<Vec<u8>>>,
    pub stored_sizes: Vec<i64>,
    pub client_sizes: Option<Vec<i64>>,
    pub indexes: Option<Vec<Vec<u8>>>,
}

impl Default for Parts {
    fn default() -> Self {
        Self {
            numbers: Vec::new(),
            etags: None,
            stored_sizes: Vec::new(),
            client_sizes: Some(Vec::new()),
            indexes: None,
        }
    }
}
