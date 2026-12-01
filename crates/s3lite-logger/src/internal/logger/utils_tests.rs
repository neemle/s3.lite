use super::{AsLogErr, BannerEscapes, error_matches, fmt_sprintf, is_ignored_error};
use crate::prelude::Error;
use anyhow::anyhow;
use std::io::{self, Write};

struct ClosedTerminal;

impl Write for ClosedTerminal {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::from(io::ErrorKind::BrokenPipe))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_disconnected_terminal_is_reported_when_moving_the_colored_banner_cursor() {
    let mut terminal = ClosedTerminal;
    let error = BannerEscapes::new(true).move_right(&mut terminal, 6).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    BannerEscapes::new(false).move_right(&mut terminal, 6).unwrap();
}

#[test]
fn a_wrapped_error_can_be_matched_and_optional_arguments_keep_the_actual_error() {
    let failure = anyhow!("context canceled").context("upload aborted");
    assert!(error_matches(&failure, &anyhow!("context canceled")));
    assert!(is_ignored_error(&failure));
    assert!(is_ignored_error(
        &anyhow!("http: Server closed").context("shutting down")
    ));
    assert!(is_ignored_error(&anyhow!("drive not found")));
    assert!(!is_ignored_error(&anyhow!("permission denied")));

    let optional = Some(anyhow!("unavailable"));
    assert_eq!(optional.as_log_err().unwrap().to_string(), "unavailable");
    let result: Result<(), Error> = Err(failure);
    assert_eq!(result.as_log_err().unwrap().to_string(), "upload aborted");
    assert!(Ok::<_, Error>(42).as_log_err().is_none());
}

#[test]
fn log_formatting_quotes_names_and_reports_incomplete_verbs() {
    assert_eq!(
        fmt_sprintf("opening %4q, attempt %d, progress %", &[&"a\nb"]),
        "opening \"a\\nb\", attempt %!d(MISSING), progress %!(NOVERB)",
    );
}
