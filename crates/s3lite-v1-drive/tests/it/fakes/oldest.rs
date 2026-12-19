use super::Fuse;
use super::metadata::entry_of;
use s3lite_ports::ports::oldest::OldestFormat;
use s3lite_stored_model::{Journal, LegacyObject, LegacyVersion, MetadataError, Version, VersionId};

/// The time every converted version of the stand-in has.
pub const OLDEST_TIME: i64 = 5;

/// The text `{"legacy"}` is a record of the oldest form, anything else does not parse.
pub struct FakeOldest {
    fuse: Fuse,
}

impl FakeOldest {
    pub fn new(fuse: Fuse) -> Self {
        Self { fuse }
    }
}

impl OldestFormat for FakeOldest {
    fn convert(&self, text: &[u8], converted: bool) -> Result<Journal, MetadataError> {
        if self.fuse.blows() {
            return Err(MetadataError::Corrupt("fuse"));
        }
        match text {
            b"{\"legacy\"}" => {
                let object = LegacyObject {
                    data_dir: if converted { b"legacy".to_vec() } else { Vec::new() },
                    ..LegacyObject::default()
                };
                let legacy = LegacyVersion {
                    id: VersionId([0; 16]),
                    modified_ns: OLDEST_TIME,
                    object,
                    body: Vec::new(),
                };
                let entry = entry_of(Version::Legacy(Box::new(legacy)), 0);
                Ok(Journal {
                    versions: vec![entry],
                    ..Journal::default()
                })
            }
            _ => Err(MetadataError::Corrupt("fake")),
        }
    }
}
