use crate::*;

// Why a version needs healing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum HealMetaError {
    #[error("legacy XL meta")]
    LegacyXLMeta,
    #[error("outdated XL meta")]
    OutdatedXLMeta,
    #[error("part corrupt")]
    PartCorrupt,
    #[error("part missing")]
    PartMissing,
}

impl HealMetaError {
/// The reason a part check result asks for healing, if it does.
    pub(super) fn of_part(part_err: i32) -> Option<Self> {
        match part_err {
            CHECK_PART_FILE_NOT_FOUND => Some(Self::PartMissing),
            CHECK_PART_FILE_CORRUPT => Some(Self::PartCorrupt),
            _ => None,
        }
    }
}
