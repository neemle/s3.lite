//! Items lowered out of `cmd/shared_with_handlers` so that the crates form a DAG (services split, phase A).



// When an upload exceeds encryptBufferThreshold ...
pub const ENCRYPT_BUFFER_THRESHOLD: i64 = 1 << 20;

// add an input buffer of this size.
pub const ENCRYPT_BUFFER_SIZE: i64 = 1 << 20;
