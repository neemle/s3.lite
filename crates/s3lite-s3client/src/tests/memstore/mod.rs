//! A small in-memory S3 behind the scripted endpoint: objects, ranges, multipart uploads, listing,
//! multi-delete and server side copy. Enough to run the client end to end.

#![allow(dead_code)]

mod state;
mod stored;
mod upload;
mod mem_s3;
mod object_put;
mod list_prefix;
mod object_target;

pub(crate) use state::State;
pub(crate) use stored::Stored;
pub(crate) use upload::Upload;
pub(crate) use mem_s3::MemS3;
pub(crate) use object_put::md5_hex;

