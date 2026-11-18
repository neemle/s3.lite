//! Stream ends and short transfers as typed errors.
//!
//! A plain `Ok(0)` read is the end of a byte stream; the types here are for the places where an end has to travel
//! as an error value: the end of a listing or entry stream ([`StreamEnd`]) and truncated input or output, which is
//! an `io::Error` of kind `UnexpectedEof` / `WriteZero` so that `std` and `tokio` failures of the same kind match
//! too (a truncation carries the [`Truncated`] payload so it is never taken for a clean end). The texts are frozen:
//! peers of other versions compare them (`restoreTransport` maps "unexpected EOF" and "short write" to an
//! incomplete body), and the matchers also accept them as plain text for errors that came back from a peer.
use std::io::{Error, ErrorKind};

use crate::{has_where, ErrSource, WireCode};

/// Wire text of [`unexpected_eof`].
pub const UNEXPECTED_EOF_TEXT: &str = "unexpected EOF";
/// Wire text of [`StreamEnd`].
pub const STREAM_END_TEXT: &str = "EOF";
/// Wire text of [`short_write`].
pub const SHORT_WRITE_TEXT: &str = "short write";

/// The end of an entry stream (a metacache listing, a directory walk): the producer has nothing more to send.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
#[error("EOF")]
pub struct StreamEnd;

impl WireCode for StreamEnd {
    const ALL: &'static [StreamEnd] = &[StreamEnd];
}

/// Payload of [`unexpected_eof`]: marks a truncated input apart from a clean end of the same `io::ErrorKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
#[error("unexpected EOF")]
pub struct Truncated;

/// The input ended inside a record.
pub fn unexpected_eof() -> Error {
    Error::new(ErrorKind::UnexpectedEof, Truncated)
}

/// The output accepted fewer bytes than offered.
pub fn short_write() -> Error {
    Error::new(ErrorKind::WriteZero, SHORT_WRITE_TEXT)
}

fn is_kind(cause: &(dyn std::error::Error + 'static), kind: ErrorKind) -> Option<bool> {
    cause.downcast_ref::<Error>().map(|io_error| io_error.kind() == kind)
}

/// Does the chain hold a truncated input: a [`Truncated`], any `UnexpectedEof` `io::Error`, or the wire text
/// `unexpected EOF` (an error that came back from a peer as plain text)?
pub fn is_unexpected_eof<E: ErrSource + ?Sized>(error: &E) -> bool {
    has_where(error, |cause| {
        is_kind(cause, ErrorKind::UnexpectedEof).unwrap_or(false) || cause.is::<Truncated>() || cause.to_string() == UNEXPECTED_EOF_TEXT
    })
}

/// Does the chain hold a clean end of a stream: a [`StreamEnd`], the wire text `EOF`, or an `UnexpectedEof`
/// `io::Error` of another origin that stands for the end (the tar, csv and rpc readers report their end that way)
/// but not a [`Truncated`]?
pub fn is_stream_end<E: ErrSource + ?Sized>(err: &E) -> bool {
    has_where(err, |cause| {
        let foreign_eof = cause
            .downcast_ref::<Error>()
            .is_some_and(|io_error| io_error.kind() == ErrorKind::UnexpectedEof && !io_error.get_ref().is_some_and(<dyn std::error::Error + std::marker::Send + std::marker::Sync + 'static>::is::<Truncated>));
        foreign_eof || cause.is::<StreamEnd>() || cause.to_string() == STREAM_END_TEXT
    })
}

/// The end of a stream in whatever form it arrived: [`StreamEnd`] or a truncated input.
pub fn is_end_or_truncated<E: ErrSource + ?Sized>(error: &E) -> bool {
    is_stream_end(error) || is_unexpected_eof(error)
}
