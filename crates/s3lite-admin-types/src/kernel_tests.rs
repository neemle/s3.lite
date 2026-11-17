//! Unit tests of the kernel release seam.
use super::*;

#[test]
fn an_unreadable_release_file_is_an_unknown_version() {
    assert_eq!(kernelVersionAt("/nonexistent/osrelease"), 0);
    assert!(kernelVersionAt("/proc/sys/kernel/osrelease") > 0);
}
