/// A decoded block: its bytes (also when the block is bad: whatever ReadAll returned) and the error.
pub(crate) struct Decoded {
    pub data: Vec<u8>,
    pub err: Option<String>,
}
