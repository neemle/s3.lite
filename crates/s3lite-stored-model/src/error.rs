use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetadataError {
    Unrecognized,
    OlderForm,
    NewerForm,
    Corrupt(&'static str),
    Invalid(&'static str),
    TooManyVersions,
    /// A record the server's decoder refuses, with its words.
    Refused(String),
    /// A record whose bytes do not match its checksum, or that cannot hold what it says it holds.
    Damaged,
}

impl fmt::Display for MetadataError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unrecognized => out.write_str("not a version metadata record"),
            Self::OlderForm => out.write_str("version metadata record of an older form"),
            Self::NewerForm => out.write_str("version metadata record of a newer form"),
            Self::Corrupt(what) => write!(out, "corrupt version metadata: {what}"),
            Self::Invalid(what) => write!(out, "invalid version: {what}"),
            Self::TooManyVersions => out.write_str("too many versions of one object"),
            Self::Refused(words) => out.write_str(words),
            Self::Damaged => out.write_str("damaged version metadata"),
        }
    }
}

impl std::error::Error for MetadataError {}
