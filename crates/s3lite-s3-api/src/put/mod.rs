//! PutObject: validation, authorization with the request tags, replication trust, default bucket encryption, the
//! compress/hash/encrypt reader chain, preconditions, object lock, replication scheduling, the write and its reply.

mod constants;
mod put_functions;
mod origin;
mod pipeline;
mod job;
mod input;
mod compression;
mod hash_mode;
mod trailers;

pub(crate) use constants::MIN_COMPRESSIBLE_SIZE;
pub(crate) use put_functions::{
    body_reader, checked_size, compressed, hashed, metadata_of, object_info_fn, payload_sha256,
    put_object, put_object_as, trailer_slot,
};
pub(crate) use origin::Origin;
pub(crate) use pipeline::Pipeline;
pub(crate) use input::Input;
pub(crate) use compression::Compression;
pub(crate) use hash_mode::HashMode;
pub(crate) use trailers::Trailers;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod storage_class_tests;

#[cfg(test)]
mod replica_size_tests;
