//! `pkg::console`: theme colors, tagged lines, the printing helpers and the exiting `Fatal*` forms (run in a child
//! process so that `process::exit` does not end the test run).
use s3lite_config::pkg::console as con;
use crate::common::{child_case, run_child, Child};

#[test]
fn colorize_if_uses_the_theme() {
    assert_eq!(con::colorize_if("Error", "bad", true), "\x1b[31mbad\x1b[0m");
    assert_eq!(con::colorize_if("Info", 42, true), "\x1b[36m42\x1b[0m");
    assert_eq!(con::colorize_if("Print", "plain", true), "plain", "an uncolored key is left alone");
    assert_eq!(con::colorize_if("NoSuchKey", "x", true), "x");
    assert_eq!(con::colorize_if("Error", "bad", false), "bad");
}

#[test]
fn set_color_replaces_a_theme_entry() {
    con::set_color("Custom1", "\x1b[1;35m");
    assert_eq!(con::colorize_if("Custom1", "x", true), "\x1b[1;35mx\x1b[0m");
    con::set_color("Custom1", con::Color("\x1b[33m".to_string()));
    assert_eq!(con::colorize_if("Custom1", "x", true), "\x1b[33mx\x1b[0m");
    con::set_color("Custom1", con::Color("\x1b[34m".to_string()));
    assert_eq!(con::colorize_if("Custom1", "x", true), "\x1b[34mx\x1b[0m");
    con::set_color("Custom1", "\x1b[35m".to_string());
    assert_eq!(con::colorize_if("Custom1", "x", true), "\x1b[35mx\x1b[0m");
    con::set_color("Custom1", "");
    assert_eq!(con::colorize_if("Custom1", "x", true), "x");
}

#[test]
fn colorize_follows_the_terminal_state() {
    // under the test harness stdout is a pipe, so color is off
    assert_eq!(con::is_color_on(), std::io::IsTerminal::is_terminal(&std::io::stdout()) && std::env::var_os("NO_COLOR").is_none());
    let expect = if con::is_color_on() { "\x1b[31mx\x1b[0m" } else { "x" };
    assert_eq!(con::colorize("Error", "x"), expect);
}

#[test]
fn tagged_lines_name_the_program_and_the_stream() {
    let prog = con::program_name();
    assert!(!prog.is_empty() && !prog.contains('/') && !prog.contains('\\'));
    assert_eq!(con::tagged_line("Info", "hello", false), (true, format!("{prog}: hello")));
    assert_eq!(con::tagged_line("Debug", "d", false), (false, format!("{prog}: <DEBUG> d")));
    assert_eq!(con::tagged_line("Error", "e", false), (false, format!("{prog}: <ERROR> e")));
    assert_eq!(con::tagged_line("Fatal", "f", false), (false, format!("{prog}: <ERROR> f")));
    let (to_out, colored) = con::tagged_line("Info", "c", true);
    if std::env::var_os("NO_COLOR").is_none() {
        assert!(to_out && colored == format!("\x1b[36m{prog}: c\x1b[0m"), "{colored:?}");
    }
    let (_, red) = con::tagged_line("Error", "c", true);
    if std::env::var_os("NO_COLOR").is_none() {
        assert!(red.starts_with("\x1b[31m") && red.ends_with("\x1b[0m"), "{red:?}");
    }
}

#[test]
fn sprintf_style_formatting_in_debugf() {
    // `Debugf_` fills one verb per argument; checked through the child process output below
    let out = child("debugf");
    assert!(out.stderr.contains("<DEBUG> a=1 b=2 % 3 %!v(MISSING) end"), "{}", out.stderr);
}

fn child(case: &str) -> Child {
    run_child("console::child_entry", case)
}

/// Entry point of the child process (ignored in normal runs).
#[test]
#[ignore]
fn child_entry() {
    let Some(case) = child_case() else { return };
    match case.as_str() {
        "debugf" => con::debugf_("a=%v b=%d %% %5.2f %s end", &[&1, &2, &3]),
        "info" => {
            con::info("one");
            con::infoln(&["two", "three"]);
            con::println("plain");
        }
        "error" => con::errorln("bad thing"),
        "fatal" => con::log_fatal("fatal text"),
        "fatalf" => con::fatalf("fatalf text"),
        "fatalln" => con::fatalln(&["fatal", "ln"]),
        other => panic!("unknown case {other}"),
    }
}

#[test]
fn info_goes_to_stdout_without_color_on_a_pipe() {
    let out = child("info");
    assert!(out.stdout.contains("one"), "{}", out.stdout);
    assert!(out.stdout.contains(": two three\n"), "{}", out.stdout);
    assert!(out.stdout.contains("plain\n"));
    assert!(!out.stdout.contains('\x1b'), "pipes get no colors");
}

#[test]
fn error_goes_to_stderr() {
    let out = child("error");
    assert!(out.stderr.contains("<ERROR> bad thing\n"), "{}", out.stderr);
}

#[test]
fn fatal_forms_print_and_exit_with_status_one() {
    for (case, want) in [("fatal", "fatal text"), ("fatalf", "fatalf text"), ("fatalln", "fatal ln\n")] {
        let out = child(case);
        assert_eq!(out.code, Some(1), "{case}");
        assert!(out.stderr.contains(&format!("<ERROR> {want}")), "{case}: {}", out.stderr);
    }
}
