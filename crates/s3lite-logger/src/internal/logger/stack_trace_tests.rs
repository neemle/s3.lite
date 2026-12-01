use super::{StackTrace, get_source};

#[test]
fn a_backtrace_keeps_source_locations_and_stops_the_trace_at_an_unlocated_frame() {
    let trace = StackTrace::parse(
        "stack backtrace:\n\
         0: s3lite/logger::write\n\
              at C:\\work\\logger.rs:41:10\n\
         1: s3lite::notify\n\
              at crates/notify.rs:17:2\n\
         2: native_thread\n\
         3: s3lite::start\n\
              at crates/start.rs:89:6\n",
    );

    assert_eq!(trace.frames().len(), 4);
    assert_eq!(trace.frames()[1].line, 17);
    assert_eq!(trace.frames()[2].line, 0);
    assert_eq!(trace.source(0), r"C:\work\logger.rs:41:logger::write()");
    assert_eq!(trace.trace(1), ["crates/notify.rs:17:s3lite::notify()"]);
    assert!(get_source(usize::MAX).is_empty());
}

#[test]
fn backtrace_parser_ignores_noise_and_accepts_missing_debug_columns() {
    let trace = StackTrace::parse(
        "note: debug symbols may be unavailable\n\
         : a missing frame index\n\
         at an unattached source line\n\
         0: s3lite::rotate\n\
         at <unknown>\n",
    );

    assert_eq!(trace.frames().len(), 1);
    assert_eq!(trace.frames()[0].function, "s3lite::rotate");
    assert!(trace.frames()[0].file.is_empty());
    assert_eq!(trace.frames()[0].line, 0);
}
