use super::{is_not_exist, is_timeout};
use anyhow::{Context, anyhow};
use std::io::{self, ErrorKind};

#[test]
fn filesystem_error_checks_read_wrapped_kinds_and_the_legacy_messages() {
    let missing = Err::<(), _>(io::Error::from(ErrorKind::NotFound)).context("opening format metadata").unwrap_err();
    assert!(is_not_exist(&missing));
    assert!(!is_timeout(&missing));

    let deadline = Err::<(), _>(io::Error::from(ErrorKind::TimedOut)).context("reading format metadata").unwrap_err();
    assert!(is_timeout(&deadline));
    assert!(!is_not_exist(&deadline));

    for message in [
        "open metadata: no such file or directory",
        "metadata file does not exist",
        "The system cannot find the file specified.",
    ] {
        assert!(is_not_exist(&anyhow!(message)), "{message}");
    }
    assert!(!is_not_exist(&anyhow!("permission denied")));
}
