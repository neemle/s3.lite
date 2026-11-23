use crate::cmd::*;

/// What a drive error is when it is reported at start-up.
pub(super) enum DriveFault {
    XlBackend,
    UnsupportedDisk,
    DiskNotDir,
    DiskAccessDenied,
    FaultyDisk,
    DiskFull,
    InconsistentDisk,
    Unexpected,
}

impl DriveFault {
pub(super) fn of(error: &anyhow::Error) -> DriveFault {
        let kinds = [
            (StorageError::XLBackend, DriveFault::XlBackend),
            (StorageError::UnsupportedDisk, DriveFault::UnsupportedDisk),
            (StorageError::DiskNotDir, DriveFault::DiskNotDir),
            (StorageError::DiskAccessDenied, DriveFault::DiskAccessDenied),
            (StorageError::FaultyDisk, DriveFault::FaultyDisk),
            (StorageError::DiskFull, DriveFault::DiskFull),
            (StorageError::InconsistentDisk, DriveFault::InconsistentDisk),
        ];
        kinds.into_iter().find(|(kind, _)| storage_errors_is(error, kind)).map_or(DriveFault::Unexpected, |(_, fault)| fault)
    }
}
