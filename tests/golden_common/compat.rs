//! The compatibility profile the recorded goldens were written under: the vendor name of the original server and the system
//! volume it wrote. Both come from `tests/fixtures/vendor_compat.txt` (line 1: the vendor name, line 2: the system volume),
//! so that no Rust source holds the name; the volume is the independent expectation the derivation is checked against.
#![allow(dead_code)]
use s3lite_kernel::domain::kernel::vendor::Vendor;

const FIXTURE: &str = include_str!("../fixtures/vendor_compat.txt");

/// The vendor profile the goldens belong to.
pub fn compat_vendor() -> Vendor {
    let name = FIXTURE.lines().next().expect("the fixture names the vendor");
    Vendor::new(name).expect("the fixture name is a valid vendor name")
}

/// The system volume at the root of every golden drive, as the fixture records it.
pub fn compat_sys_volume() -> &'static str {
    FIXTURE.lines().nth(1).expect("the fixture names the system volume")
}

#[test]
fn the_compat_profile_derives_the_recorded_system_volume() {
    assert_eq!(compat_vendor().sys_volume(), compat_sys_volume());
}
