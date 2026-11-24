//! Restarting the process: only a program that is there and can be executed replaces the process.
use super::service::restart_with;
use std::os::unix::fs::PermissionsExt;

#[test]
fn a_program_that_is_not_there_or_cannot_be_executed_is_not_started() {
    let missing = restart_with(&["/no/such/program/anywhere".to_string()]).unwrap_err();
    assert!(!missing.to_string().is_empty());

    let path = std::env::temp_dir().join(format!("s3lite-restart-{}", std::process::id()));
    std::fs::write(&path, b"#!/no/such/interpreter
").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let refused = restart_with(&[path.to_string_lossy().into_owned(), "argument".to_string()]);
    std::fs::remove_file(&path).unwrap();
    assert!(refused.is_err(), "a script of an interpreter that is not there is not executed");
}

const PROBE: &str = "S3LITE_RESTART_PROBE";

// The process restarts itself with the arguments it was started with. A test cannot let its own process be replaced, so it
// starts this very test binary under a program name that is nowhere: the child asks to restart, and the program it was
// started as cannot be found, so the restart reports it (and the child, which is the process that runs the call, writes the
// coverage of the call).
#[test]
fn a_process_started_under_a_name_that_is_not_there_cannot_restart_itself() {
    if std::env::var_os(PROBE).is_some() {
        let refused = super::service::restart_process().unwrap_err();
        assert!(!refused.to_string().is_empty());
        return;
    }
    use std::os::unix::process::CommandExt;
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .arg0("/no/such/program/anywhere")
        .args(["--exact", "cmd::service_tests::a_process_started_under_a_name_that_is_not_there_cannot_restart_itself", "--nocapture", "--test-threads=1"])
        .env(PROBE, "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success() && text.contains("1 passed"), "{text} {}", String::from_utf8_lossy(&output.stderr));
}
