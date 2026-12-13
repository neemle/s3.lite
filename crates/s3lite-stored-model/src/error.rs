use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetadataError {
    Unrecognized,
    OlderForm,
    NewerForm,
    Corrupt(&'static str),
    Invalid(&'static str),
    TooManyVersions,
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
        }
    }
}

impl std::error::Error for MetadataError {}
