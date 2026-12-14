//! What changes when the standard streams are terminals: the color of the debug lines and the width of the line
//! shown for a syntax error. Each case runs in a child process whose stream is a pseudo terminal.
use crate::common::{child_case, scratch};
use s3lite_config::pkg::{console as con, quick};
use std::sync::Arc;

struct NoStore;

#[async_trait::async_trait]
impl quick::ConfigStore for NoStore {
    async fn get(&self, _: &str) -> anyhow::Result<Option<Vec<u8>>> {
        Ok(None)
    }

    fn endpoints(&self) -> Vec<String> {
        Vec::new()
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Versioned {
    version: String,
}

/// Replaces the descriptor `stream` with a pseudo terminal of `columns` and returns the side that reads it.
fn attach_terminal(stream: libc::c_int, columns: u16) -> libc::c_int {
    let size = libc::winsize { ws_row: 24, ws_col: columns, ws_xpixel: 0, ws_ypixel: 0 };
    let (mut master, mut slave) = (0, 0);
    // SAFETY: the out pointers are valid, name and termios are optional; the descriptors stay open for the whole run.
    unsafe {
        assert_eq!(libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null(), &size), 0);
        assert_eq!(libc::dup2(slave, stream), stream);
    }
    master
}

fn read_line_from(master: libc::c_int) -> String {
    let mut shown = Vec::new();
    while !shown.contains(&b'\n') {
        let mut buffer = [0u8; 512];
        // SAFETY: the buffer is valid for its length.
        let count = unsafe { libc::read(master, buffer.as_mut_ptr().cast(), buffer.len()) };
        assert!(count > 0, "the terminal closed");
        shown.extend_from_slice(&buffer[..count as usize]);
    }
    String::from_utf8_lossy(&shown).to_string()
}

const BROKEN: &str = "{\"version\": \"1\", \"some key\": ,}";

/// Entry point of the child process (ignored in normal runs).
#[test]
#[ignore]
fn child_entry() {
    let Some(case) = child_case() else { return };
    match case.as_str() {
        "color" | "no_color" | "color_off" => {
            let master = attach_terminal(2, 80);
            con::set_debug_color(if case == "color_off" { "" } else { "\x1b[31m" });
            con::debugf("to a terminal\n");
            println!("SHOWN<<{:?}>>", read_line_from(master));
        }
        "percent" => {
            con::debugf_("SHOWN<<%d%% at the end %", &[&7]);
            eprintln!(">>");
        }
        "narrow" => {
            attach_terminal(1, 3);
            let file = scratch("narrow_tty").join("bad.json");
            std::fs::write(&file, BROKEN).unwrap();
            let none: Option<Arc<NoStore>> = None;
            let error = quick::load_config(&file.to_string_lossy(), &none, &mut Versioned::default()).unwrap_err();
            eprintln!("SHOWN<<{error}>>");
        }
        other => panic!("unknown case {other}"),
    }
}

/// The text between the markers of a child run of `case`; `no_color` sets NO_COLOR for it.
fn shown(case: &str, no_color: bool) -> String {
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "terminal::child_entry", "--ignored", "--nocapture", "--test-threads=1"])
        .env("S3L_CASE", case)
        .env_remove("NO_COLOR");
    if no_color {
        command.env("NO_COLOR", "1");
    }
    let output = command.output().unwrap();
    let all = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    let text = all.split("SHOWN<<").nth(1).and_then(|rest| rest.split(">>").next());
    text.unwrap_or_else(|| panic!("nothing shown: {all}")).to_string()
}

#[test]
fn a_terminal_gets_the_debug_line_in_color() {
    let line = shown("color", false);
    assert!(line.starts_with("\"\\u{1b}[31m") && line.contains("<DEBUG> to a terminal"), "{line}");
    assert!(line.contains("\\u{1b}[0m"), "{line}");
}

#[test]
fn a_terminal_gets_plain_text_with_no_color_or_without_a_color() {
    for (case, no_color) in [("no_color", true), ("color_off", false)] {
        let line = shown(case, no_color);
        assert!(line.contains("<DEBUG> to a terminal") && !line.contains("\\u{1b}"), "{case}: {line}");
    }
}

#[test]
fn a_percent_sign_at_the_end_of_a_format_is_printed_as_it_is() {
    let line = shown("percent", false);
    assert_eq!(line.trim_end(), "7% at the end %");
}

#[test]
fn a_terminal_narrower_than_the_marker_shows_the_whole_line() {
    let error = shown("narrow", false);
    let read_up_to_the_error = &BROKEN[..BROKEN.find(",}").unwrap() + 1];
    assert!(error.contains(&format!("    1: {read_up_to_the_error}  <<<<")), "{error}");
}
