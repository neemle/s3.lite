//! The colour helpers: plain text where stdout is no terminal, on a dumb one, with `NO_COLOR` and after the switch is
//! turned off; escape sequences on a terminal. The switch is read once for a process, so each terminal case is a child.
use std::os::fd::RawFd;
use std::process::Command;

use s3lite_kernel::domain::kernel::color::{
    bg_red, bg_yellow, black, blue, bold, fg_white, green, is_terminal, red, red_bold, turn_off, yellow, yellow_bold,
};

type Painter = fn(&str) -> String;

const EVERY_PAINTER: [(Painter, &str); 11] = [
    (bold, "1"), (red_bold, "31;1"), (red, "31"), (blue, "34"), (yellow, "33"), (green, "32"), (yellow_bold, "33;1"),
    (bg_yellow, "43"), (black, "30"), (bg_red, "41"), (fg_white, "37"),
];

const CASE: &str = "S3LITE_KERNEL_TEST_COLOR_CASE";

fn assert_plain() {
    for (paint, _) in EVERY_PAINTER {
        assert_eq!(paint("body"), "body");
    }
}

#[test]
fn no_helper_adds_escapes_to_captured_output() {
    assert_plain();
    turn_off();
    assert!(!is_terminal());
    assert_plain();
}

/// Puts a new pseudo terminal in the place of stdout.
fn stdout_to_a_terminal() {
    let (mut master, mut slave): (RawFd, RawFd) = (0, 0);
    // SAFETY: the out pointers are valid, the other arguments are optional; the descriptors stay open until the exit.
    unsafe {
        assert_eq!(libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null(), std::ptr::null()), 0);
        assert_eq!(libc::dup2(slave, 1), 1);
    }
}

#[test]
fn child_on_a_terminal() {
    let Ok(case) = std::env::var(CASE) else { return };
    stdout_to_a_terminal();
    if case == "colored" {
        assert!(is_terminal());
        for (paint, codes) in EVERY_PAINTER {
            assert_eq!(paint("body"), format!("\x1b[{codes}mbody\x1b[0m"));
        }
        turn_off();
    }
    assert!(!is_terminal());
    assert_plain();
    eprintln!("checked {case}");
}

fn run_on_a_terminal(case: &str, term: &str, no_color: bool) {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", "color::child_on_a_terminal", "--nocapture", "--test-threads=1"]);
    command.env(CASE, case).env("TERM", term).env_remove("NO_COLOR");
    if no_color {
        command.env("NO_COLOR", "1");
    }
    let result = command.output().unwrap();
    let errors = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success() && errors.contains(&format!("checked {case}")), "{errors}");
}

#[test]
fn a_terminal_is_painted_until_the_switch_is_turned_off() {
    run_on_a_terminal("colored", "xterm", false);
}

#[test]
fn a_dumb_terminal_is_not_painted() {
    run_on_a_terminal("dumb", "dumb", false);
}

#[test]
fn a_terminal_with_no_color_set_is_not_painted() {
    run_on_a_terminal("no-color", "xterm", true);
}
