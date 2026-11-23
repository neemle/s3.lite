//! The behaviour of `ObjectInfo` (lifecycle options, replication state, actual and decrypted sizes, multipart detection,
//! the sealed part checksums) and its copies.

mod object_an;
mod an_object;
mod constants;
mod opens_everything;
mod fails_with;

use object_an::{base64_of, checksum_blob, metadata, moment, part, sealed_user_defined, with_checksum};
use constants::{SEALED_OVERHEAD};
use opens_everything::{OpensEverything};
use fails_with::{FailsWith};
