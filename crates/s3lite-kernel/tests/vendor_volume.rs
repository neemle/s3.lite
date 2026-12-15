//! The metadata prefix on a volume, under a process profile other than the default: the profile is set once for a process,
//! so this is a process of its own.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_kernel::domain::kernel::vendor::{self, Vendor};

#[test]
fn the_user_keys_of_a_volume_are_those_of_the_server_that_made_it() {
    let acme = Vendor::new("acme").unwrap();
    vendor::install(acme.clone()).unwrap();
    let MetaPrefix::Upstream(own) = MetaPrefix::upstream_of(&acme) else { panic!("an upstream prefix") };
    let MetaPrefix::Upstream(other) = MetaPrefix::upstream_of(&Vendor::new("other").unwrap()) else { panic!("an upstream prefix") };

    // a volume of the installed profile
    let theirs = SysDirs::for_vendor(&acme);
    assert_eq!(MetaPrefix::S3lite.on_volume(&theirs), MetaPrefix::Split { internal: None, user: Some(own) });
    assert_eq!(MetaPrefix::Upstream(own).on_volume(&theirs), MetaPrefix::Upstream(own));
    assert_eq!(MetaPrefix::Upstream(other).on_volume(&theirs), MetaPrefix::Split { internal: Some(other), user: Some(own) });

    // the native volume
    let native = SysDirs::for_vendor(&Vendor::default());
    assert_eq!(MetaPrefix::S3lite.on_volume(&native), MetaPrefix::S3lite);
    assert_eq!(MetaPrefix::Upstream(own).on_volume(&native), MetaPrefix::Split { internal: Some(own), user: None });

    // a volume of neither
    let unrelated = SysDirs::new(".custom.sys").unwrap();
    assert_eq!(MetaPrefix::Upstream(own).on_volume(&unrelated), MetaPrefix::Upstream(own));
}
