use super::*;

mod cli_flags;
mod cli_help_and_defaults;
use cli_flags::{server};
use cli_help_and_defaults::{ENV_LOCK, UnsetOnDrop};

#[test]
fn a_closed_stdout_pipe_reports_the_help_write_error() {
    use std::io::Write;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::net::UnixStream;
    use std::process::Command;

    const CHILD: &str = "S3LITE_APP_UNIT_TEST_CLI_PIPE";
    if std::env::var_os(CHILD).is_some() {
        unsafe extern "C" {
            fn dup(fd: i32) -> i32;
            fn dup2(source: i32, destination: i32) -> i32;
        }
        std::io::stdout().flush().unwrap();
        let saved = unsafe { dup(1) };
        assert!(saved >= 0);
        let saved = unsafe { OwnedFd::from_raw_fd(saved) };
        let (writer, reader) = UnixStream::pair().unwrap();
        drop(reader);
        assert_eq!(unsafe { dup2(writer.as_raw_fd(), 1) }, 1);
        let args = vec!["s3lite".to_string(), "--help".to_string()];
        let result = parse("s3lite", &args);
        assert_eq!(unsafe { dup2(saved.as_raw_fd(), 1) }, 1);
        let error = result.err().unwrap();
        assert_eq!(error.kind(), clap::error::ErrorKind::Io);
        assert!(error.to_string().contains("Broken pipe"), "{error}");
        return;
    }

    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "cmd::cli::tests::a_closed_stdout_pipe_reports_the_help_write_error", "--nocapture"])
        .env(CHILD, "1")
        .output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success() && stdout.contains("1 passed"), "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
}
