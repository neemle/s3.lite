//! The process-global vendor profile, in a process of its own: a profile other than the default is installed here, which the
//! unit tests of the crate (one process for all of them) must never do.
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_kernel::domain::kernel::vendor::{self, Vendor, VendorError};

#[test]
fn an_installed_profile_is_what_every_derivation_reads_and_it_cannot_change() {
    let acme = Vendor::new("acme").unwrap();
    assert!(vendor::active().is_default(), "before the install the default profile is active");

    let installed = vendor::install(acme.clone()).unwrap();
    assert_eq!(installed, &acme);
    assert_eq!(vendor::active(), &acme);
    assert_eq!(SysDirs::standard().meta(), ".acme.sys", "the system volume follows the installed profile");

    assert_eq!(vendor::install(acme.clone()).unwrap(), &acme, "the same profile again is accepted");
    let error = vendor::install(Vendor::default()).unwrap_err();
    assert_eq!(error, VendorError::AlreadyInstalled { active: "acme".into(), requested: "s3lite".into() });
    assert_eq!(vendor::active(), &acme, "a refused install changes nothing");
}
