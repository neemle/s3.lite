//! Like `vendor_at_start`, with the vendor name set by the config environment file: reading the file must not use the profile
//! either. A process of its own: the profile is set once.
use s3lite_kernel::domain::kernel::vendor::{self, ENV_VENDOR_COMPAT};
use s3lite_kernel::pkg::envname;

const FIXTURE: &str = include_str!("../../../tests/fixtures/vendor_compat.txt");

#[test]
fn the_vendor_name_of_the_config_environment_file_is_installed_before_anything_reads_it() {
    let name = FIXTURE.lines().next().expect("the fixture names the vendor");
    let file = std::env::temp_dir().join(format!("s3lite-vendor-at-start-{}.env", std::process::id()));
    std::fs::write(&file, format!("{ENV_VENDOR_COMPAT}={name}\n")).expect("the file");
    envname::override_var(ENV_VENDOR_COMPAT, None);
    envname::override_var("S3LITE_CONFIG_ENV_FILE", file.to_str());

    let status = s3lite_app::main(
        vec!["s3lite".to_string(), "--version".to_string()],
        s3lite_app::restart_process,
    )
    .expect("the entry runs");
    std::fs::remove_file(&file).expect("the file goes");

    assert_eq!((status, vendor::active().name()), (0, name));
}
