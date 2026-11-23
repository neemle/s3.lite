//! s3lite-bucket-types (rank R5): the bucket metadata record and the object lock rules (DOS-106, DOS-92).
//!
//! * [`BucketMetadata`]: the record of one bucket (the configuration documents as stored, the parsed forms next to them), its
//!   msgpack codec, the parse, encrypt and merge rules of the configuration documents and the per-file update types.
//! * the object lock rules: the retention and legal hold checks of a put, a delete and a replicated write.
//!
//! They live below the engine, replication and IAM crates because those crates call them directly; the services that load,
//! cache and save the record (`s3lite-bucket-meta`) rank above them. The module layout mirrors the `cmd` namespace of the core
//! so that the moved files keep their paths.
#![warn(unused_must_use)]
#![recursion_limit = "256"]

/// The namespace the moved files name their siblings in (`crate::cmd::X`).
mod cmd {
    pub use crate::*;
}

/// The `internal` namespace of the moved files, from the crates below.
mod internal {
    
    pub use s3lite_bucket_rules::internal::event;
    
    pub use s3lite_crypto::internal::crypto;
    pub use s3lite_crypto::internal::kms;
    
    
    pub use s3lite_http::internal::http;
    pub use s3lite_logger::internal::logger;
    
    
    
}

mod prelude;
use s3lite_msgp as msgp;
use s3lite_host_ports::{HostPorts, HubAny};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_state::Svc;
use s3lite_types::cmd::BucketUsageInfo;
use s3lite_types::cmd::{ObjectExistsAsDirectory, ObjectInfo};
use s3lite_admin_types as admin_types;

pub mod bucket_meta_types;
pub use bucket_meta_types::*;
pub mod bucket_metadata_gen;
pub mod bucket_object_lock;
pub use bucket_object_lock::*;
pub mod object_lock_overwrite;
pub use object_lock_overwrite::*;
pub mod object_lock_put;
pub use object_lock_put::*;
pub mod object_lock_replicated;
pub use object_lock_replicated::*;
pub mod config_documents;
pub use config_documents::*;
pub mod policy_strict;
pub use policy_strict::*;
pub mod bucket_config_names;
pub use bucket_config_names::*;
pub mod encryption_error;
pub use encryption_error::*;
pub mod internal_logging;
pub use internal_logging::*;
pub mod target_config_parsing;
pub use target_config_parsing::*;
pub mod timestamps;
pub use timestamps::*;
pub mod pool_object_state;
pub use pool_object_state::*;
pub mod bucket_meta_ports;
pub use bucket_meta_ports::*;
pub mod object_io;
pub use object_io::*;
pub mod config_common;
