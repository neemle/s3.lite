//! `pkg::console`: theme colors, tagged lines, the printing helpers and the exiting `Fatal*` forms (run in a child
//! process so that `process::exit` does not end the test run).
use s3lite_config::pkg::console as con;
use crate::common::{child_case, run_child, Child};

#[test]
fn colorize_if_uses_the_theme() {
    assert_eq!(con::ColorizeIf("Error", "bad", true), "\x1b[31mbad\x1b[0m");
    assert_eq!(con::ColorizeIf("Info", 42, true), "\x1b[36m42\x1b[0m");
    assert_eq!(con::ColorizeIf("Print", "plain", true), "plain", "an uncolored key is left alone");
    assert_eq!(con::ColorizeIf("NoSuchKey", "x", true), "x");
    assert_eq!(con::ColorizeIf("Error", "bad", false), "bad");
}

#[test]
fn set_color_replaces_a_theme_entry() {
    con::SetColor("Custom1", "\x1b[1;35m");
    assert_eq!(con::ColorizeIf("Custom1", "x", true), "\x1b[1;35mx\x1b[0m");
    con::SetColor("Custom1", con::Color("\x1b[33m".to_string()));
    assert_eq!(con::ColorizeIf("Custom1", "x", true), "\x1b[33mx\x1b[0m");
    con::SetColor("Custom1", &con::Color("\x1b[34m".to_string()));
    assert_eq!(con::ColorizeIf("Custom1", "x", true), "\x1b[34mx\x1b[0m");
    con::SetColor("Custom1", "\x1b[35m".to_string());
    assert_eq!(con::ColorizeIf("Custom1", "x", true), "\x1b[35mx\x1b[0m");
    con::SetColor("Custom1", "");
    assert_eq!(con::ColorizeIf("Custom1", "x", true), "x");
}

#[test]
fn colorize_follows_the_terminal_state() {
    // under the test harness stdout is a pipe, so color is off
    assert_eq!(con::IsColorOn(), std::io::IsTerminal::is_terminal(&std::io::stdout()) && std::env::var_os("NO_COLOR").is_none());
    let expect = if con::IsColorOn() { "\x1b[31mx\x1b[0m" } else { "x" };
    assert_eq!(con::Colorize("Error", "x"), expect);
}

#[test]
fn tagged_lines_name_the_program_and_the_stream() {
    let prog = con::ProgramName();
    assert!(!prog.is_empty() && !prog.contains('/') && !prog.contains('\\'));
    assert_eq!(con::TaggedLine("Info", "hello", false), (true, format!("{prog}: hello")));
    assert_eq!(con::TaggedLine("Debug", "d", false), (false, format!("{prog}: <DEBUG> d")));
    assert_eq!(con::TaggedLine("Error", "e", false), (false, format!("{prog}: <ERROR> e")));
    assert_eq!(con::TaggedLine("Fatal", "f", false), (false, format!("{prog}: <ERROR> f")));
    let (to_out, colored) = con::TaggedLine("Info", "c", true);
    if std::env::var_os("NO_COLOR").is_none() {
        assert!(to_out && colored == format!("\x1b[36m{prog}: c\x1b[0m"), "{colored:?}");
    }
    let (_, red) = con::TaggedLine("Error", "c", true);
    if std::env::var_os("NO_COLOR").is_none() {
        assert!(red.starts_with("\x1b[31m") && red.ends_with("\x1b[0m"), "{red:?}");
    }
}

#[test]
fn printing_helpers_do_not_fail() {
    // the output goes to the real stdout/stderr of the test process; the child test below checks the text
    con::Print("a");
    con::Print(&["a", "b"]);
    con::Print(&vec![1, 2]);
    con::Print(&String::from("s"));
    con::Print(&["a", "b"][..]);
    con::Println(&String::from("s"));
    con::Println(&["a", "b"][..]);
    con::Debugln(&vec!["d"][..]);
    con::Printf("formatted\n");
    con::Println("line");
    con::Println(&["x", "y"]);
    con::Println(&vec![3, 4]);
    con::Debug("d");
    con::Debugf("df\n");
    con::Debugf_("a=%v b=%d %% %5.2f %", &[&1, &2, &3]);
    con::Debugln(&["d1", "d2"]);
    con::Info("i");
    con::Infof("if\n");
    con::Infoln("iln");
    con::Error("e");
    con::Errorf("ef\n");
    con::Errorln(&["e1"]);
    con::Eraseline();
    // nothing to print for an empty argument list
    con::Infoln(&Vec::<String>::new());
    con::Errorln(&[0u8; 0]);
    con::Debugln(&Vec::<u8>::new());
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
        "debugf" => con::Debugf_("a=%v b=%d %% %5.2f %s end", &[&1, &2, &3]),
        "info" => {
            con::Info("one");
            con::Infoln(&["two", "three"]);
            con::Println("plain");
        }
        "error" => con::Errorln("bad thing"),
        "fatal" => con::Fatal("fatal text"),
        "fatalf" => con::Fatalf("fatalf text"),
        "fatalln" => con::Fatalln(&["fatal", "ln"]),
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
