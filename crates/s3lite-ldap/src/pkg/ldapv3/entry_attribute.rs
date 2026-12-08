
/// EntryAttribute - holds a single attribute.
#[derive(Clone, Debug, Default)]
pub struct EntryAttribute {
    /// Name is the name of the attribute
    pub name: String,
    /// Values contain the string values of the attribute
    pub values: Vec<String>,
    /// ByteValues contain the raw values of the attribute
    pub byte_values: Vec<Vec<u8>>,
}
