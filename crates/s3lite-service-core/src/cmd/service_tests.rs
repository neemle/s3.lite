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
