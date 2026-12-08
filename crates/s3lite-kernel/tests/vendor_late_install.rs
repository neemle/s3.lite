//! A read of the process-global profile before the install is detected: every identifier derived from that read carries the
//! default name and stays, so another profile is refused afterwards instead of mixing two names in one process. A process of its
//! own: the profile is set once.
use s3lite_kernel::domain::kernel::vendor::{self, Vendor, VendorError};

#[test]
fn a_profile_cannot_be_installed_once_the_default_one_was_used() {
    assert!(vendor::active().is_default(), "without an install the default profile is active");

    let error = vendor::install(Vendor::new("acme").unwrap()).unwrap_err();
    assert_eq!(error, VendorError::AlreadyInstalled { active: "s3lite".into(), requested: "acme".into() });
    assert!(vendor::active().is_default(), "a refused install changes nothing");
    assert!(vendor::install(Vendor::default()).unwrap().is_default(), "the profile in use may be installed");
}
