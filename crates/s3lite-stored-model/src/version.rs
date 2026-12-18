use crate::error::MetadataError;
use crate::legacy::LegacyObject;
use crate::object::ObjectVersion;

pub type Entries = Vec<(Vec<u8>, Vec<u8>)>;

pub type Fingerprint = [u8; 4];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct VersionId(pub [u8; 16]);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DataDirId(pub [u8; 16]);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataDirectory {
    Id(DataDirId),
    Named(Vec<u8>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionKind {
    Object,
    DeleteMarker,
    Legacy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteMarker {
    pub id: VersionId,
    pub modified_ns: i64,
    pub system: Option<Entries>,
}

impl DeleteMarker {
    pub fn new(id: VersionId, modified_ns: i64) -> Self {
        Self {
            id,
            modified_ns,
            system: Some(Entries::new()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyVersion {
    pub id: VersionId,
    pub modified_ns: i64,
    pub object: LegacyObject,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnreadableVersion {
    pub id: VersionId,
    pub modified_ns: i64,
    pub kind: VersionKind,
    pub reason: MetadataError,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Version {
    Object(Box<ObjectVersion>),
    DeleteMarker(DeleteMarker),
    Legacy(Box<LegacyVersion>),
    Unreadable(UnreadableVersion),
}

impl Version {
    pub fn id(&self) -> VersionId {
        match self {
            Self::Object(object) => object.id,
            Self::DeleteMarker(marker) => marker.id,
            Self::Legacy(legacy) => legacy.id,
            Self::Unreadable(unreadable) => unreadable.id,
        }
    }

    pub fn modified_ns(&self) -> i64 {
        match self {
            Self::Object(object) => object.modified_ns,
            Self::DeleteMarker(marker) => marker.modified_ns,
            Self::Legacy(legacy) => legacy.modified_ns,
            Self::Unreadable(unreadable) => unreadable.modified_ns,
        }
    }

    pub fn kind(&self) -> VersionKind {
        match self {
            Self::Object(_) => VersionKind::Object,
            Self::DeleteMarker(_) => VersionKind::DeleteMarker,
            Self::Legacy(_) => VersionKind::Legacy,
            Self::Unreadable(unreadable) => unreadable.kind,
        }
    }

    pub fn system(&self) -> &[(Vec<u8>, Vec<u8>)] {
        match self {
            Self::Object(object) => object.system.as_deref().unwrap_or_default(),
            Self::DeleteMarker(marker) => marker.system.as_deref().unwrap_or_default(),
            Self::Legacy(_) | Self::Unreadable(_) => &[],
        }
    }

    pub fn data_dir(&self) -> Option<DataDirectory> {
        match self {
            Self::Object(object) => Some(DataDirectory::Id(object.data_dir)),
            Self::Legacy(legacy) => Some(DataDirectory::Named(legacy.object.data_dir.clone())),
            Self::DeleteMarker(_) | Self::Unreadable(_) => None,
        }
    }
}
