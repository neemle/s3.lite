//! Boots that the server refuses: every refusal is reported to the operator and ends the command with status 1, the process
//! does not exit (the exit function of the logger is replaced by a recorder), and nothing is written to a drive that holds a
//! volume of another system directory.
#[path = "common/server.rs"]
mod server;

use server::*;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn run(arguments: &[String]) -> i32 {
    wait_for_exit(start_server(arguments.to_vec()), Duration::from_secs(120))
}

#[test]
fn a_server_that_cannot_start_reports_why_and_ends_with_status_one() {
    let directory = TempDir::new("boot-refused");
    let exits: Arc<Mutex<Vec<i32>>> = Arc::new(Mutex::new(Vec::new()));
    let recorder = exits.clone();
    *s3lite_api::internal::logger::EXIT_FUNC.write() = Arc::new(move |code| recorder.lock().unwrap().push(code));
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe {
        std::env::set_var("HOME", directory.join("home"));
        std::env::remove_var("S3LITE_ROOT_USER");
        std::env::remove_var("S3LITE_ROOT_PASSWORD");
    }
    let certs = directory.join("certs");
    let address = format!("127.0.0.1:{}", free_port());

    // no drives: the usage of the command is printed, nothing is logged as a fatal error
    assert_eq!(
        run(&[
            "--certs-dir".to_string(),
            certs.clone(),
            "server".to_string(),
            "--address".to_string(),
            address.clone()
        ]),
        1
    );
    assert!(exits.lock().unwrap().is_empty());

    // a root user without a password
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_ROOT_USER", ROOT_USER) };
    let drive = directory.join("drive");
    assert_eq!(
        run(&[
            "--certs-dir".to_string(),
            certs.clone(),
            "server".to_string(),
            "--address".to_string(),
            address.clone(),
            drive.clone()
        ]),
        1
    );
    assert_eq!(*exits.lock().unwrap(), vec![1]);
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_ROOT_PASSWORD", ROOT_PASSWORD) };

    // a drive that holds the system volume of another vendor name is refused and left as it is
    let drives: Vec<String> = (1..=4)
        .map(|number| directory.join(&format!("drive{number}")))
        .collect();
    std::fs::create_dir_all(format!("{}/.acme.sys", drives[1])).unwrap();
    std::fs::write(format!("{}/.acme.sys/format.json", drives[1]), "{}").unwrap();
    let mut arguments = vec![
        "--certs-dir".to_string(),
        certs,
        "server".to_string(),
        "--address".to_string(),
        address,
    ];
    arguments.extend(drives.iter().cloned());
    assert_eq!(run(&arguments), 1);
    assert_eq!(*exits.lock().unwrap(), vec![1, 1]);
    assert!(!std::path::Path::new(&format!("{}/.s3lite.sys", drives[1])).exists());
}
