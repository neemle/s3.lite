use crate::object::ObjectVersion;

pub type Entries = Vec<(Vec<u8>, Vec<u8>)>;

pub type Fingerprint = [u8; 4];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VersionId(pub [u8; 16]);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DataDirId(pub [u8; 16]);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteMarker {
    pub id: VersionId,
    pub modified_ns: i64,
    pub system: Option<Entries>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyVersion {
    pub id: VersionId,
    pub modified_ns: i64,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Version {
    Object(Box<ObjectVersion>),
    DeleteMarker(DeleteMarker),
    Legacy(LegacyVersion),
}

impl Version {
    pub fn id(&self) -> VersionId {
        match self {
            Self::Object(object) => object.id,
            Self::DeleteMarker(marker) => marker.id,
            Self::Legacy(legacy) => legacy.id,
        }
    }

    pub fn modified_ns(&self) -> i64 {
        match self {
            Self::Object(object) => object.modified_ns,
            Self::DeleteMarker(marker) => marker.modified_ns,
            Self::Legacy(legacy) => legacy.modified_ns,
        }
    }

    pub fn system(&self) -> &[(Vec<u8>, Vec<u8>)] {
        match self {
            Self::Object(object) => object.system.as_deref().unwrap_or_default(),
            Self::DeleteMarker(marker) => marker.system.as_deref().unwrap_or_default(),
            Self::Legacy(_) => &[],
        }
    }

    pub fn data_dir(&self) -> Option<DataDirId> {
        match self {
            Self::Object(object) => Some(object.data_dir),
            Self::DeleteMarker(_) | Self::Legacy(_) => None,
        }
    }
}
