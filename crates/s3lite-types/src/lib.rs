//! s3lite-types (rank R5): the vocabulary the object-store core shares with every layer above it. It holds data
//! shapes and pure helpers, no I/O and no global state: object / file / disk / bucket info, the xl.meta formats, the
//! endpoint and setup types, storage and object errors, the S3 API error codes and XML list shapes, and the
//! replication / lifecycle / IAM / erasure status vocabulary.
//!
//! The crate is filled in W3 of the workspace split (spec c5998d3e, relocation list R0..R14 of cce6fbc2): first the
//! items that lower stems need move into [`reloc`] (one module per relocation step, the old stems re-export them), then
//! the type stems themselves move in. Until the move is complete this crate only contains what has been relocated.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
pub mod prelude;
pub mod domain;
pub mod reloc;
