//! `pkg::console`: the printing helpers, run in a child process of this test binary because they write to the real
//! stdout and stderr of the process.
use crate::it_tests::common::{child_case, run_child, Child};
use crate::pkg::console as con;

fn child(case: &str) -> Child {
    run_child("console::child_entry", case)
}

/// Entry point of the child process (ignored in normal runs).
#[test]
#[ignore]
fn child_entry() {
    let Some(case) = child_case() else { return };
    match case.as_str() {
        "debugf_" => con::debugf_("a=%v b=%d %% %5.2f %s end\n", &[&1, &2, &3]),
        "debugf_empty" => con::debugf_("never printed %v", &[]),
        "debugf" => con::debugf("plain debug text\n"),
        "debugln" => {
            con::debugln("one");
            con::debugln(&["two", "three"]);
            con::debugln(&"four".to_string());
            con::debugln(&[0u8; 0]);
        }
        "debug_color" => {
            con::set_debug_color("");
            con::debugln("after the color was switched off");
        }
        "print" => {
            con::printf("formatted\n");
            con::println("plain");
            con::println(&["a", "b"]);
        }
        other => panic!("unknown case {other}"),
    }
}

#[test]
fn debugf_fills_one_verb_per_argument_and_goes_to_stderr() {
    let out = child("debugf_");
    assert!(out.stderr.contains("<DEBUG> a=1 b=2 % 3 %!v(MISSING) end\n"), "{}", out.stderr);
    assert!(!out.stdout.contains("<DEBUG>"), "debug lines never go to stdout");
    assert!(!out.stderr.contains('\x1b'), "a pipe gets no colors");
}

#[test]
fn debugf_without_arguments_prints_nothing() {
    let out = child("debugf_empty");
    assert!(!out.stderr.contains("never printed"), "{}", out.stderr);
}

#[test]
fn debugf_prints_the_text_as_it_is() {
    assert!(child("debugf").stderr.contains("<DEBUG> plain debug text\n"));
}

#[test]
fn debugln_prints_each_operand_list_on_a_line_and_nothing_for_an_empty_one() {
    let out = child("debugln");
    let lines: Vec<&str> = out.stderr.lines().filter(|line| line.contains("<DEBUG>")).collect();
    assert_eq!(lines.len(), 3, "{}", out.stderr);
    assert!(lines[0].ends_with("<DEBUG> one"), "{}", lines[0]);
    assert!(lines[1].ends_with("<DEBUG> two three"), "{}", lines[1]);
    assert!(lines[2].ends_with("<DEBUG> four"), "{}", lines[2]);
}

#[test]
fn the_debug_color_can_be_switched_off() {
    assert!(child("debug_color").stderr.contains("<DEBUG> after the color was switched off\n"));
}

#[test]
fn printing_goes_to_stdout() {
    let out = child("print");
    assert!(out.stdout.contains("formatted\nplain\na b\n"), "{}", out.stdout);
}
