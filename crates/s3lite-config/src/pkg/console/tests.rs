//! Unit tests of the console helpers that need private access: line rendering and the Go-verb substitution.
use super::*;

#[test]
fn the_debug_line_names_the_program_and_is_colored_only_on_a_terminal() {
    let program = program_name();
    assert!(!program.is_empty() && !program.contains('/') && !program.contains('\\'), "{program}");
    assert_eq!(debug_line("\x1b[37m", "text", false, false), format!("{program}: <DEBUG> text"), "a pipe gets no color");
    assert_eq!(debug_line("\x1b[37m", "text", true, true), format!("{program}: <DEBUG> text"), "NO_COLOR switches the color off");
    assert_eq!(debug_line("", "text", true, false), format!("{program}: <DEBUG> text"), "an empty color is no color");
    assert_eq!(debug_line("\x1b[37m", "text", true, false), format!("\x1b[37m{program}: <DEBUG> text\x1b[0m"));
}

#[test]
fn the_debug_color_can_be_replaced() {
    assert_eq!(*DEBUG_COLOR.read(), "\x1b[37m", "white by default");
    set_debug_color("\x1b[35m");
    assert_eq!(*DEBUG_COLOR.read(), "\x1b[35m");
    set_debug_color("");
    assert_eq!(*DEBUG_COLOR.read(), "");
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
