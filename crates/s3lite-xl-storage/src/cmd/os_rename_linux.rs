#![warn(unused_must_use)]
use crate::cmd::os_rename_nolinux::rename_typed;
use crate::prelude::Result;

// reference returns the bare syscall.Errno here, which is not an *os.PathError; the failure is
// reported as an os.LinkError, which asPathErr (isSysErrPathNotFound) likewise never treats as a
// PathError.
pub(crate) fn rename_sys(source: &str, destination: &str) -> Result<()> {
    // The error is an os.LinkError (not a bare io error): asPathErr must not see a PathError here, or a missing source
    // would be classified like a missing path component and surface as FileAccessDenied instead of FileNotFound.
    rename_typed(source, destination)
}
