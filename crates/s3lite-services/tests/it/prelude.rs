//! The names the tests of this binary share: the services, the object layer port, the storage port and the data types.
pub use s3lite_ctx::Ctx;
pub use s3lite_metacache::cmd::MetaCacheEntry;
pub use s3lite_ports::cmd::*;
pub use s3lite_ports::ports::object::*;
pub use s3lite_ports::ports::storage::{DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath, VersionLoc};
pub use s3lite_services::cmd::*;
pub use s3lite_types::cmd::*;
pub use s3lite_types::reloc::readers::*;
pub use s3lite_types::reloc::usage::{DeleteMarkerMTime, DeletedObject, ObjectToDelete, ObjectV};

pub type Error = anyhow::Error;
pub type Result<T> = std::result::Result<T, Error>;
