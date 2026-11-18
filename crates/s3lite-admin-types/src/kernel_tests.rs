//! Unit tests of the kernel release seam.
use super::*;

#[test]
fn an_unreadable_release_file_is_an_unknown_version() {
    assert_eq!(kernel_version_at("/nonexistent/osrelease"), 0);
    assert!(kernel_version_at("/proc/sys/kernel/osrelease") > 0);
}
