//! PORT OF go-src/cmd/os-rename_nolinux.go (30 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_types::reloc::misc::RenameError;

// renameTyped is the rename whose failure is a RenameError (not a bare io error), see isLinkError.
pub fn renameTyped(src: &str, dst: &str) -> Result<()> {
    s3lite_sysio::fsops::rename(src, dst)
        .map_err(|source| anyhow::Error::new(RenameError { from: src.to_string(), to: dst.to_string(), source }))
}
