//! The texts of the grid errors that peers exchange as plain strings stay frozen (a reference node compares
//! them).
use s3lite_errkit::WireCode;
use s3lite_grid::internal::grid::{GridCtxError, MuxProtoError};

#[test]
fn mux_protocol_texts_are_the_reference_texts() {
    assert_eq!(MuxProtoError::UnknownHandler.to_string(), "unknown mux handler");
    assert_eq!(MuxProtoError::HandlerAlreadyExists.to_string(), "mux handler already exists");
    assert_eq!(MuxProtoError::IncorrectSequence.to_string(), "out-of-sequence item received");
    assert_eq!(MuxProtoError::from_wire("unknown mux handler"), Some(MuxProtoError::UnknownHandler));
}

#[test]
fn cancellation_causes_are_the_reference_texts() {
    assert_eq!(GridCtxError::Canceled.to_string(), "context canceled");
    assert_eq!(GridCtxError::DeadlineExceeded.to_string(), "context deadline exceeded");
    assert_eq!(GridCtxError::from_wire("context canceled"), Some(GridCtxError::Canceled));
    assert_eq!(GridCtxError::from_wire("something else"), None);
}
