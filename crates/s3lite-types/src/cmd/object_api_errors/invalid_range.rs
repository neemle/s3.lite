
// InvalidRange - invalid range typed error.
#[derive(Debug, Clone, Default)]
pub struct InvalidRange {
    pub offset_begin: i64,
    pub offset_end: i64,
    pub resource_size: i64,
}

impl InvalidRange {
pub fn error(&self) -> String {
        let invalid_range = self;
        format!("The requested range 'bytes={}-{}' is not satisfiable", invalid_range.offset_begin, invalid_range.offset_end)
    }
}

impl std::fmt::Display for InvalidRange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for InvalidRange {}
