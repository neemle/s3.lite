//! Relocation step: see `reloc/mod.rs`.

#![warn(unused_must_use)]

mod constants;
mod bitrot_verify;
mod object_lock_request;
mod health_options;
mod health_result_es_health;
mod health_result;
mod heal_object_fn;
mod copy_object_plan;
mod walk_dir_options;
mod highway_bitrot;
mod bitrot_hash;
mod bitrot_algorithm;
mod bitrot_verifier;
mod bitrot_stream_spec;
mod data_movement_error;

pub(crate) use constants::{BITROT_ALGORITHMS, ERASURE_ALGORITHM, TIER_FVID, TIER_FV_MARKER, TIER_SKIP_FVID};
pub use constants::{
    BLAKE2B512, DEFAULT_BITROT_ALGORITHM, HIGHWAY_HASH256, HIGHWAY_HASH256_S,
    MAGIC_HIGHWAY_HASH256_KEY, SHA256, TIME_SENTINEL1970, VERSION_PURGE_STATUS_KEY,
    X_SRV_DATA_MOV, X_SRV_HEALING,
};
pub(crate) use bitrot_verify::{hash_order, parse_internal_replication_state};
pub use bitrot_verify::{
    bitrot_algorithm_from_string, bitrot_shard_file_size, bitrot_verify, conv_part_err_to_int,
    multipart_marker_time, multipart_upload_time, new_bitrot_verifier,
};
pub use object_lock_request::ObjectLockRequest;
pub use health_options::HealthOptions;
pub use health_result_es_health::HealthResultESHealth;
pub use health_result::HealthResult;
pub use heal_object_fn::HealObjectFn;
pub use copy_object_plan::CopyObjectPlan;
pub use walk_dir_options::WalkDirOptions;
pub(crate) use highway_bitrot::HighwayBitrot;
pub use bitrot_hash::BitrotHash;
pub use bitrot_algorithm::BitrotAlgorithm;
pub use bitrot_verifier::BitrotVerifier;
pub use bitrot_stream_spec::BitrotStreamSpec;
pub use data_movement_error::DataMovementError;

use bitrot_verify::{unsupported_bitrot_algorithm};
