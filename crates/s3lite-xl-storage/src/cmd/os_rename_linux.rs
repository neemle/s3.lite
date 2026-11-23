//! PORT OF go-src/cmd/os-rename_linux.go (30 lines)
#![warn(unused_must_use)]
use crate::cmd::os_rename_nolinux::rename_typed;
use s3lite_types::prelude::Result;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

//go:build linux
// RenameSys is low level call in case of Linux this uses syscall.Rename() directly.
// Go returns the bare syscall.Errno here, which is not an *os.PathError; the failure is reported as an
// os.LinkError, which asPathErr (isSysErrPathNotFound) likewise never treats as a PathError.
pub(crate) fn rename_sys(source: &str, destination: &str) -> Result<()> {
    // The error is an os.LinkError (not a bare io error): asPathErr must not see a PathError here, or a missing source
    // would be classified like a missing path component and surface as FileAccessDenied instead of FileNotFound.
    rename_typed(source, destination)
}
