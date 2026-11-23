
// InvalidPart One or more of the specified parts could not be found
#[derive(Debug, Clone, Default)]
pub struct InvalidPart {
    pub part_number: i32,
    pub exp_e_tag: String,
    pub got_e_tag: String,
}

impl InvalidPart {
pub fn error(&self) -> String {
        let invalid_part = self;
        format!("Specified part could not be found. PartNumber {}, Expected {}, got {}", invalid_part.part_number, invalid_part.exp_e_tag, invalid_part.got_e_tag)
    }
}

impl std::fmt::Display for InvalidPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for InvalidPart {}
