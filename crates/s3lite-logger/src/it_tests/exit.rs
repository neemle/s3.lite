//! The default exit function of the fatal messages ends the process. It cannot be observed in-process, so the test runs
//! itself again as a child process (the test binary with this one test selected) and looks at how the child ended.
use anyhow::anyhow;
use crate::internal::logger::{self as logger, BannerEscapes};

const CHILD: &str = "S3LITE_LOGGER_EXIT_CHILD";
const TEST: &str = "it_tests::exit::the_default_exit_function_ends_the_process_with_status_one";

#[test]
fn the_default_exit_function_ends_the_process_with_status_one() {
    if std::env::var_os(CHILD).is_some() {
        // the child: output goes to its stderr and the exit function is the default one
        logger::log_fatal(anyhow!("cannot start"), "stop", &[]);
        panic!("the fatal message did not end the process");
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST, "--nocapture", "--test-threads=1"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{}", String::from_utf8_lossy(&output.stderr));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("FATAL") && stderr.contains("cannot start"), "{stderr}");
}

#[test]
fn the_banner_escapes_are_written_only_while_colors_are_on() {
    let colors = BannerEscapes::new(true);
    let mut written: Vec<u8> = Vec::new();
    colors.save_attributes(&mut written).unwrap();
    colors.restore_attributes(&mut written).unwrap();
    colors.move_right(&mut written, 6).unwrap();
    assert_eq!(written, b"\x1b7\x1b8\x1b[6C");

    let plain = BannerEscapes::new(false);
    let mut nothing: Vec<u8> = Vec::new();
    plain.save_attributes(&mut nothing).unwrap();
    plain.restore_attributes(&mut nothing).unwrap();
    plain.move_right(&mut nothing, 6).unwrap();
    assert!(nothing.is_empty());
}
