//! S3 client v7 Client.
//!
//! Signatures follow the reference API with `context.Context` kept as a leading, *generic* argument
//! (`ctx: &C`, any type, ignored) because call sites pass `&Context`, `&CancellationToken`,
//! `&context::Background()`, `&r.Context()`, ... interchangeably.
//!
//! The network layer is real: hand written Signature V4/V2 (`signer.rs`), request building,
//! retry and error decoding (`request.rs`), XML (de)serialisation (`xml.rs`) on top of reqwest.

#![warn(unused_must_use)]

mod constants;
mod client;
mod meta_part;
mod part_read;
mod object_ref;
mod upload_ref;
mod object_upload;
mod payload_checksums;
mod part_upload;
mod copy_object_options;
mod put_args;
mod part_slice;
mod list_v2_args;
mod core;
mod client_inner_impls;
mod list_cursor;

pub use client::Client;
pub use meta_part::{new, new_core, new_for_known_endpoint};
#[cfg(test)]
pub(crate) use meta_part::new_with;
#[cfg(test)]
pub(crate) use part_read::{check_part_number, drop_kms_key_for_amazon, optimal_part_info};
pub use object_ref::ObjectRef;
pub use upload_ref::UploadRef;
pub use object_upload::ObjectUpload;
pub use payload_checksums::PayloadChecksums;
pub use part_upload::PartUpload;
pub use copy_object_options::CopyObjectOptions;
pub use list_v2_args::ListV2Args;
pub use core::Core;

