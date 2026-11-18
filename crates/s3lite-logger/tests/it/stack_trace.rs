//! `StackTrace`: the text of `std::backtrace::Backtrace` read into frames, and the `file:line:function()` lines.
use s3lite_logger::internal::logger::{StackFrame, StackTrace};

const TEXT: &str = "\
   0: first::function
             at /src/a.rs:10:5
   1: path/with::slash::second
   2: third
             at /src/c.rs:7:1
   3: fourth
";

fn frame(function: &str, file: &str, line: u32) -> StackFrame {
    StackFrame { function: function.into(), file: file.into(), line }
}

#[test]
fn frames_are_read_with_and_without_locations() {
    let stack = StackTrace::parse(TEXT);
    assert_eq!(
        stack.frames(),
        [
            frame("first::function", "/src/a.rs", 10),
            frame("path/with::slash::second", "", 0),
            frame("third", "/src/c.rs", 7),
            frame("fourth", "", 0)
        ]
    );
}

#[test]
fn lines_that_are_no_frames_are_ignored() {
    let stack = StackTrace::parse("stack backtrace:\nnote: some hint\n   x: not numbered\n: empty index\n             at /orphan.rs:1:1\n   0: only\n");
    assert_eq!(stack.frames(), [frame("only", "", 0)]);
}

#[test]
fn a_location_without_line_and_column_leaves_the_file_unknown() {
    let stack = StackTrace::parse("   0: broken\n             at nowhere\n   1: unnumbered\n             at /f.rs:abc:3\n");
    assert_eq!(stack.frames(), [frame("broken", "", 0), frame("unnumbered", "/f.rs", 0)]);
}

#[test]
fn source_names_one_frame_and_trace_stops_at_the_first_frame_without_a_file() {
    let stack = StackTrace::parse(TEXT);
    assert_eq!(stack.source(0), "/src/a.rs:10:first::function()");
    assert_eq!(stack.source(1), ":0:with::slash::second()", "the function is the part after the last slash");
    assert_eq!(stack.source(9), "");
    assert_eq!(stack.trace(0), ["/src/a.rs:10:first::function()"]);
    assert_eq!(stack.trace(2), ["/src/c.rs:7:third()"]);
    assert!(stack.trace(1).is_empty());
    assert!(stack.trace(9).is_empty());
}

#[test]
fn the_stack_of_the_running_thread_can_be_captured() {
    let stack = StackTrace::capture();
    assert!(!stack.frames().is_empty());
    assert!(stack.frames().iter().any(|frame| frame.function.contains("the_stack_of_the_running_thread_can_be_captured")));
    assert_eq!(StackTrace::default().frames().len(), 0);
}

#[test]
fn the_source_of_a_frame_of_the_running_thread_names_a_function() {
    assert!(s3lite_logger::internal::logger::get_source(0).ends_with("()"));
    assert_eq!(s3lite_logger::internal::logger::get_source(100_000), "");
}
