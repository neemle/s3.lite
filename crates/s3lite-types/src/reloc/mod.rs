//! Relocated items, one module per relocation step of the W3 plan. Each module is owned by one extraction agent; the
//! cmd stem an item came from re-exports it (`pub use s3lite_types::reloc::<m>::*;`) so every old path keeps resolving.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
pub mod reserved; // R3: reserved metadata / bucket prefixes
pub mod xl_consts; // R6: nullVersionID, ReadOptions
pub mod api_shapes; // R4: XML list shapes (Bucket, Object, Metadata)
pub mod api_errors; // R8: APIError, APIErrorResponse, ErrXxx codes
pub mod replication; // R5: replication status / state / metrics vocabulary
pub mod ilm; // R11: lifecycle / transition / restore vocabulary
pub mod iam; // R9: IAM vocabulary used by ports
pub mod erasure; // R10: erasure / heal / pool vocabulary
pub mod usage; // R12: data-usage cache types, ObjectToDelete, DeletedObject, OwnedErr, LockContext
pub mod layout; // R13: poolDisksLayout, disksLayout, serverCtxt
pub mod usage_cache; // R12: data-usage cache (dataUsageCache, dataUsageEntry, tierStats, allTierStats, ...)
pub mod hostnet; // R1: local host / IP helpers of cmd::net (need logger, config, StringSet)
pub mod readers; // R2: PutObjReader, GetObjectReader
pub mod misc; // phase 2: getURLScheme, blockSizeV2, archive keys, isLinkError, GetInternalReplicationState
pub mod locking; // R12: LockContext, NsObjects (ports-level locking vocabulary)
