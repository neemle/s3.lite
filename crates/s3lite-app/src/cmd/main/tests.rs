use super::*;
use crate::testkit::{fresh_app, Environment, RecordedExits};

fn command_line(text: &str) -> Vec<String> {
    std::iter::once("/usr/bin/s3lite").chain(text.split_whitespace()).map(String::from).collect()
}

fn restarted() -> anyhow::Result<()> {
    Ok(())
}

fn run_main(line: &str) -> i32 {
    main(fresh_app(), restarted, &command_line(line))
}

#[test]
fn a_mistyped_command_is_matched_with_the_commands_that_are_close_to_it() {
    assert_eq!(find_closest_commands("serv"), vec!["server"], "a prefix");
    assert_eq!(find_closest_commands("sever"), vec!["server"], "a missing character");
    assert_eq!(find_closest_commands("healthchek"), vec!["healthcheck"]);
    assert!(find_closest_commands("completely-different").is_empty());
}

#[test]
fn an_unknown_command_exits_with_status_one_and_help_and_version_with_zero() {
    let _environment = Environment::lock();
    assert_eq!(run_main("frobnicate"), 1);
    assert_eq!(run_main("serv"), 1, "the suggestions are printed for a near miss");
    assert_eq!(run_main("--help"), 0);
    assert_eq!(run_main("--version"), 0);
    assert_eq!(run_main(""), 0, "no command prints the help");
    assert_eq!(run_main("--no-such-flag"), 1, "a command line clap rejects");
}

#[test]
fn a_healthcheck_with_a_bad_command_line_fails_before_any_probe() {
    let _environment = Environment::lock();
    assert_eq!(run_main("healthcheck bogus"), 1);
    assert_eq!(run_main("healthcheck --address nonsense"), 1, "the address cannot be split");
}

#[test]
fn the_name_of_the_program_is_the_name_of_the_file_it_was_started_as() {
    let _environment = Environment::lock();
    // the program name decides what the help says, an empty argument list has no name at all
    assert_eq!(main(fresh_app(), restarted, &["/opt/bin/other-name".to_string(), "--help".to_string()]), 0);
    assert_eq!(main(fresh_app(), restarted, &[]), 0);
}

#[test]
fn the_version_text_names_the_version_and_the_license() {
    let version = version_banner("s3lite");
    assert!(version.contains("s3lite version") && version.contains("Runtime:") && version.contains("Source compatibility:") && version.contains("License:"), "{version}");
    assert!(version.contains("Copyright:") && version.contains("Modifications:"), "{version}");
    print_srv_version("s3lite");
}

#[test]
fn a_server_without_drives_prints_its_usage_and_exits_with_status_one() {
    let mut environment = Environment::lock();
    for name in ["S3LITE_ARGS", "S3LITE_VOLUMES", "MINIO_ARGS", "MINIO_VOLUMES", "SILO_ARGS", "SILO_VOLUMES"] {
        environment.remove(name);
    }
    let _exits = RecordedExits::install(&environment);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _enter = runtime.enter();
    let status = runtime.block_on(async { tokio::task::spawn_blocking(|| run_main("server")).await.unwrap() });
    assert_eq!(status, 1);
}

#[test]
fn the_process_entry_builds_a_runtime_and_returns_help_status() {
    const CHILD: &str = "S3LITE_APP_UNIT_TEST_MAIN";
    if std::env::var_os(CHILD).is_some() {
        assert_eq!(crate::main(command_line("--help"), restarted).unwrap(), 0);
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "cmd::main::tests::the_process_entry_builds_a_runtime_and_returns_help_status", "--nocapture"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
    assert!(stdout.contains("1 passed") && stdout.contains("Usage:") && stdout.contains("healthcheck"), "{stdout}");
}
