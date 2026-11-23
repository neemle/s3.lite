//! PORT OF go-src/cmd/os-rename_nolinux.go (30 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::prelude::Result;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_types::reloc::misc::RenameError;

// renameTyped is the rename whose failure is a RenameError (not a bare io error), see isLinkError.
pub(crate) fn rename_typed(src: &str, destination: &str) -> Result<()> {
    std::fs::rename(src, destination)
        .map_err(|source| anyhow::Error::new(RenameError { from: src.to_string(), to: destination.to_string(), source }))
}
