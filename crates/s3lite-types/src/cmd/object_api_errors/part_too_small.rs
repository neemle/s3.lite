
// PartTooSmall - error if part size is less than 5MB.
#[derive(Debug, Clone, Default)]
pub struct PartTooSmall {
    pub part_size: i64,
    pub part_number: i32,
    pub part_e_tag: String,
}

impl PartTooSmall {
pub fn error(&self) -> String {
        let part_too_small = self;
        format!("Part size for {} should be at least 5MB", part_too_small.part_number)
    }
}

impl std::fmt::Display for PartTooSmall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for PartTooSmall {}
