//! Unit tests of the console helpers that need private access: line rendering and the reference-verb
//! substitution.
use super::*;
use std::io;

#[test]
fn the_debug_line_names_the_program_and_is_colored_only_on_a_terminal() {
    let actual = program_name();
    assert!(!actual.is_empty() && !actual.contains('/') && !actual.contains('\\'), "{actual}");
    let program = program_name_from(Some("bin/s3lite"));
    assert_eq!(program, "s3lite");
    assert_eq!(program_name_from(None), "");
    assert_eq!(debug_line("\x1b[37m", "text", false, false, program), format!("{program}: <DEBUG> text"), "a pipe gets no color");
    assert_eq!(debug_line("\x1b[37m", "text", true, true, program), format!("{program}: <DEBUG> text"), "NO_COLOR switches the color off");
    assert_eq!(debug_line("", "text", true, false, program), format!("{program}: <DEBUG> text"), "an empty color is no color");
    assert_eq!(debug_line("\x1b[37m", "text", true, false, program), format!("\x1b[37m{program}: <DEBUG> text\x1b[0m"));
}

#[test]
fn the_debug_color_can_be_replaced() {
    assert_eq!(*DEBUG_COLOR.read(), "\x1b[37m", "white by default");
    set_debug_color("\x1b[35m");
    assert_eq!(*DEBUG_COLOR.read(), "\x1b[35m");
    set_debug_color("");
    assert_eq!(*DEBUG_COLOR.read(), "");
    set_debug_color("\x1b[37m");
}

#[test]
fn operands_are_one_per_list_element_and_one_per_string() {
    assert_eq!("a b".operands(), vec!["a b"]);
    assert_eq!(String::from("").operands(), vec![""]);
    assert_eq!(["x", "y"].operands(), vec!["x", "y"]);
    assert_eq!([1, 2, 3][..].operands(), vec!["1", "2", "3"]);
    assert!(<[u8; 0] as ConsoleArgs>::operands(&[]).is_empty());
    assert_eq!(sprintln(&["a".to_string(), "b".to_string()]), "a b\n");
    assert_eq!(sprintln(&[]), "\n");
}

#[test]
fn sprintf_substitutes_one_argument_per_verb() {
    assert_eq!(sprintf("a=%v b=%d %% %5.2f %s end", &[&1, &2, &3]), "a=1 b=2 % 3 %!v(MISSING) end");
    assert_eq!(sprintf("no verbs", &[]), "no verbs");
    assert_eq!(sprintf("%-8s|%+d|%#x", &[&"ab", &5, &255]), "ab|5|255");
    assert_eq!(sprintf("100%", &[]), "100%", "a lone trailing percent sign is kept");
    assert_eq!(sprintf("%%", &[]), "%");
}

#[test]
fn console_prints_operands_and_debug_messages_to_their_respective_streams() {
    const CHILD: &str = "S3LITE_CONFIG_CONSOLE_TEST_CHILD";
    if std::env::var_os(CHILD).is_some() {
        printf("loading configuration ");
        println(&["from", "disk"]);
        debugf("checked defaults\n");
        debugf_("loaded %d targets\n", &[&3]);
        debugln(&["running", "checks"]);
        debugf_("show only with operands", &[]);
        debugln(&[] as &[&str]);
        return;
    }

    let executable = std::env::current_exe().unwrap();
    let output = std::process::Command::new(&executable)
        .args([
            "--exact",
            "pkg::console::tests::console_prints_operands_and_debug_messages_to_their_respective_streams",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(String::from_utf8(output.stdout).unwrap().contains("loading configuration from disk\n"));
    let program = executable.file_name().unwrap().to_string_lossy();
    let expected = ["checked defaults", "loaded 3 targets", "running checks"]
        .map(|message| format!("{program}: <DEBUG> {message}\n"))
        .concat();
    assert_eq!(String::from_utf8(output.stderr).unwrap(), expected);
}

#[derive(Default)]
struct BufferedOutput {
    bytes: Vec<u8>,
    flushes: usize,
    fail_write: bool,
}

impl Write for BufferedOutput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.fail_write {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flushes += 1;
        Ok(())
    }
}

#[test]
fn debug_dispatch_skips_empty_operands_and_flushes_rendered_output() {
    let mut output = BufferedOutput::default();
    emit_debug_to("nothing to print", 0, &mut |_| panic!("empty arguments never reach the stream"));
    let operands = ["first".to_owned(), "second".to_owned()];
    emit_debug_to(&sprintln(&operands), operands.len(), &mut |text| {
        let line = debug_line("\x1b[37m", text, true, false, program_name_from(Some("/bin/s3lite")));
        write_and_flush(&mut output, &line);
    });
    assert_eq!(output.bytes, b"\x1b[37ms3lite: <DEBUG> first second\n\x1b[0m");
    assert_eq!(output.flushes, 1);
}

#[test]
fn writing_to_a_closed_stream_still_attempts_the_flush() {
    let mut output = BufferedOutput { fail_write: true, ..Default::default() };
    write_and_flush(&mut output, "not written");
    assert!(output.bytes.is_empty());
    assert_eq!(output.flushes, 1);
}

#[test]
fn console_writers_render_each_argument_once() {
    struct DisplayCount<'a>(&'a std::cell::Cell<usize>);

    impl Display for DisplayCount<'_> {
        fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            self.0.set(self.0.get() + 1);
            output.write_str("config")
        }
    }

    let count = std::cell::Cell::new(0);
    debugf("configuration loaded\n");
    debugf_("loaded %s\n", &[&DisplayCount(&count)]);
    assert_eq!(count.get(), 1);
    debugln(&[DisplayCount(&count), DisplayCount(&count)]);
    assert_eq!(count.get(), 3);
    println(&[DisplayCount(&count), DisplayCount(&count)]);
    assert_eq!(count.get(), 5);
}
