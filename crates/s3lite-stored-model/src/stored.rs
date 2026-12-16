/// The header of a version as a record stores it, whatever its type and flags say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StoredHeader {
    pub id: [u8; 16],
    pub modified_ns: i64,
    pub signature: [u8; 4],
    pub kind: u8,
    pub flags: u8,
    pub parity: u8,
    pub data: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredVersion {
    pub header: StoredHeader,
    pub body: Vec<u8>,
}

/// A record as it is stored: the version bodies are not read, the section of inline data is kept byte for byte.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StoredRecord {
    pub versions: Vec<StoredVersion>,
    pub inline: Vec<u8>,
}
