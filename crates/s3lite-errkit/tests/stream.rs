use s3lite_errkit::{
    has, is_end_or_truncated, is_stream_end, is_unexpected_eof, short_write, unexpected_eof, StreamEnd, WireCode,
    SHORT_WRITE_TEXT, UNEXPECTED_EOF_TEXT,
};
use std::io::{Error, ErrorKind};

#[test]
fn texts_are_the_frozen_wire_strings() {
    assert_eq!(StreamEnd.to_string(), "EOF");
    assert_eq!(unexpected_eof().to_string(), UNEXPECTED_EOF_TEXT);
    assert_eq!(UNEXPECTED_EOF_TEXT, "unexpected EOF");
    assert_eq!(short_write().to_string(), SHORT_WRITE_TEXT);
    assert_eq!(SHORT_WRITE_TEXT, "short write");
    assert_eq!(StreamEnd::from_wire("EOF"), Some(StreamEnd));
}

#[test]
fn a_clean_end_is_not_a_truncation_and_vice_versa() {
    let end = anyhow::Error::new(StreamEnd);
    assert!(is_stream_end(&end) && !is_unexpected_eof(&end) && is_end_or_truncated(&end));
    let cut = anyhow::Error::new(unexpected_eof());
    assert!(is_unexpected_eof(&cut) && !is_stream_end(&cut) && is_end_or_truncated(&cut));
}

#[test]
fn an_unexpected_eof_of_another_origin_is_both() {
    let foreign = anyhow::Error::new(Error::new(ErrorKind::UnexpectedEof, "early eof"));
    assert!(is_stream_end(&foreign) && is_unexpected_eof(&foreign));
    assert!(!is_stream_end(&anyhow::Error::new(Error::from(ErrorKind::NotFound))));
}

#[test]
fn matching_survives_context_and_sets() {
    use anyhow::Context;
    let wrapped = Err::<(), _>(StreamEnd).context("walking drive").unwrap_err();
    assert!(is_stream_end(&wrapped) && has(&wrapped, &StreamEnd));
    let set = s3lite_errkit::ErrorSet::join([None, Some(anyhow::Error::new(unexpected_eof()))]).unwrap();
    assert!(is_unexpected_eof(&set) && !is_stream_end(&set));
}

#[test]
fn text_matchers_and_lists_work_for_ignore_lists() {
    use s3lite_errkit::{as_matchers, ErrMatch, ErrText};
    let closed = anyhow::anyhow!("use of closed network connection");
    assert!(ErrText("use of closed network connection").matches(&closed));
    assert!(!ErrText("EOF").matches(&closed));
    let list = [StreamEnd];
    let ms = as_matchers(&list);
    assert!(ms[0].matches(&anyhow::Error::new(StreamEnd)) && !ms[0].matches(&closed));
}

#[test]
fn every_wire_form_of_an_end_is_recognised() {
    use s3lite_errkit::Truncated;
    assert!(is_unexpected_eof(&anyhow::Error::new(Truncated)));
    assert!(!is_stream_end(&anyhow::Error::new(Truncated)));
    assert!(is_unexpected_eof(&anyhow::anyhow!("unexpected EOF")));
    assert!(is_stream_end(&anyhow::anyhow!("EOF")));
    assert!(!is_unexpected_eof(&anyhow::anyhow!("something else")));
    assert!(!is_stream_end(&anyhow::anyhow!("something else")));
    assert!(!is_end_or_truncated(&anyhow::anyhow!("something else")));
}

#[test]
fn a_short_write_is_a_write_zero_error_with_its_wire_text() {
    let error = short_write();
    assert_eq!(error.kind(), ErrorKind::WriteZero);
    assert_eq!(error.to_string(), "short write");
}
