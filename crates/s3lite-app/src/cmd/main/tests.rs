use super::*;

fn command_line(text: &str) -> Vec<String> {
    std::iter::once("/usr/bin/s3lite").chain(text.split_whitespace()).map(String::from).collect()
}

fn state() -> App {
    Box::leak(Box::new(AppState::new()))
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
    let app = state();
    assert_eq!(main(app, &command_line("frobnicate")), 1);
    assert_eq!(main(app, &command_line("serv")), 1, "the suggestions are printed for a near miss");
    assert_eq!(main(app, &command_line("--help")), 0);
    assert_eq!(main(app, &command_line("--version")), 0);
    assert_eq!(main(app, &command_line("")), 0, "no command prints the help");
    assert_eq!(main(app, &command_line("--no-such-flag")), 1, "a command line clap rejects");
}

#[test]
fn a_healthcheck_with_a_bad_command_line_fails_before_any_probe() {
    let app = state();
    assert_eq!(main(app, &command_line("healthcheck bogus")), 1);
    assert_eq!(main(app, &command_line("healthcheck --address nonsense")), 1, "the address cannot be split");
}

#[test]
fn the_name_of_the_program_is_the_name_of_the_file_it_was_started_as() {
    let app = state();
    // the program name decides what the help says, an empty argument list has no name at all
    assert_eq!(main(app, &["/opt/bin/other-name".to_string(), "--help".to_string()]), 0);
}

#[test]
fn the_banners_name_the_version_and_the_license() {
    let mut banner: Vec<u8> = Vec::new();
    startup_banner(&mut banner);
    let text = String::from_utf8(banner).unwrap();
    assert!(text.contains("Copyright:") && text.contains("Modifications:") && text.contains("License:") && text.contains("Version:"), "{text}");

    let version = String::from_utf8(version_banner("s3lite").into_inner()).unwrap();
    assert!(version.contains("s3lite version") && version.contains("Runtime:") && version.contains("Source compatibility:"), "{version}");
    print_srv_version("s3lite");
}
