//! Unit tests of the kernel release seam.
use super::*;
use crate::info::sysroot::Fixture;

#[test]
fn kernel_version_uses_the_release_file_and_accepts_a_missing_patch_component() {
    let fixture = Fixture::new("kernel-release");
    assert_eq!(current_kernel_version(), 0);
    fixture.write("/proc/sys/kernel/osrelease", "6.8.12-generic\n");
    assert_eq!(current_kernel_version(), (6 << 16) | (8 << 8) | 12);
    fixture.write("/proc/sys/kernel/osrelease", "6.9\n");
    assert_eq!(current_kernel_version(), (6 << 16) | (9 << 8));
}
