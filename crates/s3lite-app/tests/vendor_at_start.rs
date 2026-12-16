//! The process entry installs the vendor name of the environment before anything derives a name from it: an earlier read would
//! lock the default profile in and the install would be refused. A process of its own: the profile is set once.
use s3lite_kernel::domain::kernel::vendor::{self, ENV_VENDOR_COMPAT};
use s3lite_kernel::pkg::envname;

const FIXTURE: &str = include_str!("../../../tests/fixtures/vendor_compat.txt");

#[test]
fn the_vendor_name_of_the_environment_is_installed_before_anything_reads_it() {
    let name = FIXTURE.lines().next().expect("the fixture names the vendor");
    envname::override_var(ENV_VENDOR_COMPAT, Some(name));

    let status = s3lite_app::main(
        vec!["s3lite".to_string(), "--version".to_string()],
        s3lite_app::restart_process,
    )
    .expect("the entry runs");

    assert_eq!((status, vendor::active().name()), (0, name));
}
