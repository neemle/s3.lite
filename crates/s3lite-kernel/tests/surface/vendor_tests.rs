//! Tests of [`s3lite_kernel::domain::kernel::vendor`].
use s3lite_kernel::domain::kernel::vendor::{ENV_VENDOR_COMPAT, Vendor, VendorError, active, arn_prefix, brand, header_prefix, header_prefix_canonical, install, name, title};

const FIXTURE: &str = include_str!("../../../../tests/fixtures/vendor_compat.txt");

/// The profile of the older server whose data must stay readable, with the system volume it wrote: both lines come from the
/// shared fixture, so that no Rust source holds the name. Kernel unit tests build their second profile from it.
pub fn compat_fixture() -> (Vendor, String) {
    let mut lines = FIXTURE.lines();
    let name = lines.next().expect("the fixture names the vendor");
    let volume = lines.next().expect("the fixture names the system volume");
    (Vendor::new(name).expect("the fixture name is a valid vendor name"), volume.to_string())
}

/// The original identifier the fixture records under `key` (the lines after the first two are `key value`).
pub fn compat_expect(key: &str) -> &'static str {
    FIXTURE.lines().skip(2).find_map(|line| line.strip_prefix(key).and_then(|rest| rest.strip_prefix(' '))).unwrap_or_else(|| panic!("the fixture has no line for {key}"))
}

#[test]
fn the_default_profile_derives_the_s3lite_identifiers() {
    let vendor = Vendor::default();
    assert_eq!(vendor.name(), "s3lite");
    assert_eq!(vendor.title(), "S3lite");
    assert_eq!(vendor.sys_volume(), ".s3lite.sys");
    assert!(vendor.is_default());
    assert_eq!(Vendor::new("s3lite"), Ok(vendor));
}

#[test]
fn the_compat_profile_derives_the_identifiers_recorded_in_the_fixture() {
    let (vendor, volume) = compat_fixture();
    assert_eq!(vendor.sys_volume(), volume);
    assert!(vendor.title().starts_with(&vendor.name()[..1].to_uppercase()));
    assert_eq!(vendor.title().to_lowercase(), vendor.name());
    assert!(!vendor.is_default());
}

#[test]
fn the_default_profile_derives_the_s3lite_prefixes() {
    let vendor = Vendor::default();
    assert_eq!(vendor.header_prefix(), "x-s3lite-");
    assert_eq!(vendor.header_prefix_canonical(), "X-S3lite-");
    assert_eq!(vendor.arn_prefix(), "arn:s3lite:");
    assert_eq!(Vendor::new("s3lite").unwrap().header_prefix(), "x-s3lite-");
}

#[test]
fn the_compat_profile_derives_the_prefixes_recorded_in_the_fixture() {
    let (vendor, _) = compat_fixture();
    assert_eq!(vendor.header_prefix(), compat_expect("header_prefix"));
    assert_eq!(vendor.header_prefix_canonical(), compat_expect("header_prefix_canonical"));
    assert_eq!(vendor.arn_prefix(), compat_expect("arn_prefix"));
    assert!(std::panic::catch_unwind(|| compat_expect("no_such_key")).is_err());
}

#[test]
fn names_that_are_not_lower_case_letters_and_digits_are_refused() {
    assert_eq!(Vendor::new(""), Err(VendorError::Empty));
    for bad in ["Acme", "ac-me", "ac_me", "ac.me", "ac me", "ac/me", ".acme", "acm\u{e9}", "ACME"] {
        assert_eq!(Vendor::new(bad), Err(VendorError::BadCharacters(bad.to_string())), "{bad:?}");
    }
    let too_long = "a".repeat(33);
    assert_eq!(Vendor::new(&too_long), Err(VendorError::TooLong(too_long.clone())));
    assert!(Vendor::new(&"a".repeat(32)).is_ok());
    assert!(Vendor::new("acme2").is_ok());
    assert!(VendorError::Empty.to_string().contains("VENDOR_COMPAT"));
    assert!(VendorError::BadCharacters("A".into()).to_string().contains("[a-z0-9]+"));
}

#[test]
fn the_lookup_reads_the_setting_once_and_blank_means_default() {
    assert!(Vendor::from_lookup(|_| None).unwrap().is_default());
    assert!(Vendor::from_lookup(|_| Some("   ".into())).unwrap().is_default());
    let named = Vendor::from_lookup(|key| (key == ENV_VENDOR_COMPAT).then(|| " acme ".to_string())).unwrap();
    assert_eq!(named.name(), "acme");
    assert_eq!(Vendor::from_lookup(|_| Some("Acme".into())), Err(VendorError::BadCharacters("Acme".into())));
    assert_eq!(Vendor::from_lookup(|key| (key != ENV_VENDOR_COMPAT).then(|| "acme".to_string())).unwrap(), Vendor::default());
}

/// The only test of this process that touches the process-global profile: it installs the default profile, so no other
/// test can see a different one. Installing another profile is covered by the integration test `vendor_install`.
#[test]
fn the_global_profile_is_the_default_until_installed_and_is_set_once() {
    assert!(active().is_default());
    let installed = install(Vendor::default()).unwrap();
    assert!(std::ptr::eq(installed, active()));
    assert!(install(Vendor::default()).is_ok(), "the same profile again is accepted");
    let other = Vendor::new("acme").unwrap();
    let error = install(other).unwrap_err();
    assert_eq!(error, VendorError::AlreadyInstalled { active: "s3lite".into(), requested: "acme".into() });
    assert!(error.to_string().contains("\"acme\"") && error.to_string().contains("\"s3lite\""));
    assert!(active().is_default());
}

#[test]
fn the_brand_spelling_capitalises_a_trailing_initialism() {
    assert_eq!(Vendor::default().brand(), "S3lite");
    assert_eq!(Vendor::new("acmeio").unwrap().brand(), "AcmeIO");
    assert_eq!(Vendor::new("io").unwrap().brand(), "Io", "a name that is nothing but the ending has its title");
    assert_eq!(compat_fixture().0.brand(), compat_expect("brand"));
}

#[test]
fn a_refused_arn_of_another_vendor_name_tells_the_default_profile_what_reads_it() {
    let hint = Vendor::default().arn_hint("arn:acme:sqs::1:webhook");
    assert!(hint.starts_with(" (") && hint.contains("VENDOR_COMPAT=acme"), "{hint}");
    for arn in ["arn:s3lite:sqs::1:webhook", "arn:aws:s3:::bucket", "arn:aws-cn:s3:::bucket", "arn:acme", "urn:acme:sqs", "arn::sqs", ""] {
        assert_eq!(Vendor::default().arn_hint(arn), "", "{arn}");
    }
    let other = Vendor::new("other").unwrap();
    assert_eq!(other.arn_hint("arn:acme:sqs::1:webhook"), "", "another profile was chosen on purpose");
}

#[test]
fn a_mistyped_resource_arn_gets_no_hint_and_every_vendor_service_does() {
    for arn in ["arn:aws:sqs::1:x", "arn:awx:s3:b1", "arn:awss3:::bucket/*", "arn:as:s3:::bucket", "arn:aw:s3tables:::bucket"] {
        assert_eq!(Vendor::default().arn_hint(arn), "", "{arn}");
    }
    for service in ["sqs", "replication", "kms", "iam", "lambda", "s3-object-lambda"] {
        assert!(Vendor::default().arn_hint(&format!("arn:acme:{service}::1:x")).contains("VENDOR_COMPAT=acme"), "{service}");
    }
}
