//! The `s3lite` binary: a request that needs no server ends the process with the status of the command.

#[test]
fn a_version_request_ends_the_process_with_success() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_s3lite")).arg("--version").output().expect("the binary starts");
    assert!(output.status.success(), "{:?}", output);
    assert!(!output.stdout.is_empty(), "the version is printed");
}
