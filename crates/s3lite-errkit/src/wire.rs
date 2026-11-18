use std::error::Error as StdError;

/// An error whose text travels between nodes. The wire string of a variant is its `Display` text and is frozen:
/// a peer of another version compares that text. `ALL` lists every variant so the receiving side maps text back
/// with [`WireCode::from_wire`] instead of keeping a second table.
pub trait WireCode: StdError + Clone + 'static {
    const ALL: &'static [Self];

    /// The variant whose wire text equals `text`.
    fn from_wire(text: &str) -> Option<Self> {
        Self::ALL.iter().find(|variant| variant.to_string() == text).cloned()
    }
}
