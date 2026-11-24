//! `toStorageErr` / `isNetworkError`: how the error of one remote call becomes the typed storage error of the caller.
use s3lite_errkit::WireCode;
use s3lite_grid::internal::grid;
use s3lite_http::internal::rest::NetworkError;
use s3lite_rpc_client::cmd::{is_network_error, storage_errors_is, to_storage_err};
use s3lite_rpc_proto::cmd::AuthTokenError;
use s3lite_types::cmd::StorageError;
use s3lite_types::domain::types::PeerError;

fn plain(text: &str) -> anyhow::Error {
    anyhow::anyhow!("{text}")
}

fn refused() -> anyhow::Error {
    let io = std::io::Error::from(std::io::ErrorKind::ConnectionRefused);
    NetworkError {
        err: anyhow::Error::new(io),
    }
    .into()
}

#[test]
fn every_storage_error_text_maps_back_to_its_variant() {
    for want in StorageError::ALL {
        let got = to_storage_err(plain(&want.to_string()));
        let expect = if *want == StorageError::DiskStale {
            StorageError::DiskNotFound
        } else {
            *want
        };
        assert_eq!(s3lite_errkit::find::<_, StorageError>(&got), Some(&expect), "text of {want:?}");
    }
}

#[test]
fn the_other_layers_sentinels_that_a_storage_peer_answers_with_keep_their_type() {
    for want in PeerError::ALL {
        let got = to_storage_err(plain(&want.to_string()));
        assert_eq!(s3lite_errkit::find::<_, PeerError>(&got), Some(want), "text of {want:?}");
    }
    for want in AuthTokenError::ALL {
        let got = to_storage_err(plain(&want.to_string()));
        assert_eq!(s3lite_errkit::find::<_, AuthTokenError>(&got), Some(want), "text of {want:?}");
    }
}

#[test]
fn transport_failures_become_a_missing_drive() {
    let refused = to_storage_err(refused());
    assert_eq!(
        s3lite_errkit::find::<_, StorageError>(&refused),
        Some(&StorageError::DiskNotFound)
    );
    let down = to_storage_err(plain(&grid::err_disconnected().to_string()));
    assert_eq!(s3lite_errkit::find::<_, StorageError>(&down), Some(&StorageError::DiskNotFound));
    let unknown_handler = to_storage_err(plain(&grid::MuxProtoError::UnknownHandler.to_string()));
    assert_eq!(
        s3lite_errkit::find::<_, StorageError>(&unknown_handler),
        Some(&StorageError::InconsistentDisk)
    );
}

/// Regression: "Invalid Handler for type: <id>" (a peer without the handler of a drive's sub-route, or a handler id
/// it does not know) used to fall through every table and reach the caller as an untyped error.
#[test]
fn an_invalid_handler_answer_is_an_inconsistent_drive() {
    for text in ["Invalid Handler", "Invalid Handler for type: StatVol", "Invalid Handler for type: 0123abcd"] {
        let got = to_storage_err(plain(text));
        assert_eq!(s3lite_errkit::find::<_, StorageError>(&got), Some(&StorageError::InconsistentDisk), "{text}");
    }
}

/// The grid layer's own answers keep their typed form (same text on the wire, now a downcastable type).
#[test]
fn the_remaining_grid_texts_keep_their_type() {
    use s3lite_grid::internal::grid::{GridCtxError, MuxProtoError, StreamError};
    for want in MuxProtoError::ALL.iter().filter(|w| **w != MuxProtoError::UnknownHandler) {
        let got = to_storage_err(plain(&want.to_string()));
        assert_eq!(s3lite_errkit::find::<_, MuxProtoError>(&got), Some(want), "{want:?}");
        assert_eq!(got.to_string(), want.to_string());
    }
    for want in GridCtxError::ALL {
        let got = to_storage_err(plain(&want.to_string()));
        assert_eq!(s3lite_errkit::find::<_, GridCtxError>(&got), Some(want), "{want:?}");
    }
    let got = to_storage_err(plain(&StreamError::StreamEof.to_string()));
    assert_eq!(s3lite_errkit::find::<_, StreamError>(&got), Some(&StreamError::StreamEof));
}

/// Every text a peer of this build can send is either typed or deliberately a plain error: no text of a typed family
/// may come back untyped, and the wire strings themselves are unchanged by the mapping.
#[test]
fn the_mapping_is_total_over_the_typed_families() {
    use s3lite_grid::internal::grid::{GridCtxError, MuxProtoError, StreamError};
    fn typed(error: &anyhow::Error) -> bool {
        s3lite_errkit::find::<_, StorageError>(error).is_some()
            || s3lite_errkit::find::<_, PeerError>(error).is_some()
            || s3lite_errkit::find::<_, AuthTokenError>(error).is_some()
            || s3lite_errkit::find::<_, MuxProtoError>(error).is_some()
            || s3lite_errkit::find::<_, GridCtxError>(error).is_some()
            || s3lite_errkit::find::<_, StreamError>(error).is_some()
            || error.downcast_ref::<std::io::Error>().is_some()
    }
    let texts = StorageError::ALL.iter().map(std::string::ToString::to_string)
        .chain(PeerError::ALL.iter().map(std::string::ToString::to_string))
        .chain(AuthTokenError::ALL.iter().map(std::string::ToString::to_string))
        .chain(MuxProtoError::ALL.iter().map(std::string::ToString::to_string))
        .chain(GridCtxError::ALL.iter().map(std::string::ToString::to_string))
        .chain(StreamError::ALL.iter().map(std::string::ToString::to_string))
        .chain(["EOF", "unexpected EOF", "unexpected end of file", "failed to fill whole buffer"].map(String::from))
        .chain([grid::err_disconnected().to_string(), "Invalid Handler for type: X".to_string()]);
    for text in texts {
        assert!(typed(&to_storage_err(plain(&text))), "{text} stays untyped");
    }
}

#[test]
fn eof_texts_become_an_unexpected_eof_io_error() {
    for text in ["EOF", "unexpected EOF", "unexpected end of file", "failed to fill whole buffer"] {
        let io = to_storage_err(plain(text))
            .downcast::<std::io::Error>()
            .expect("an io error");
        assert_eq!(io.kind(), std::io::ErrorKind::UnexpectedEof, "{text}");
    }
}

#[test]
fn unknown_texts_are_returned_unchanged() {
    let error = to_storage_err(plain("some other peer failure"));
    assert!(s3lite_errkit::find::<_, StorageError>(&error).is_none());
    assert_eq!(error.to_string(), "some other peer failure");
}

#[test]
fn network_errors_are_recognised_by_kind_and_by_the_server_closed_texts() {
    assert!(!is_network_error(None));
    assert!(is_network_error(Some(&refused())));
    assert!(is_network_error(Some(&plain("Post \"http://x\": http: Server closed"))));
    assert!(is_network_error(Some(&plain("server closed idle connection"))));
    assert!(is_network_error(Some(&plain(&grid::err_disconnected().to_string()))));
    assert!(!is_network_error(Some(&plain("file not found"))));
    // a network error whose cause is neither a down host nor a closed client is not one that takes the drive offline
    assert!(!is_network_error(Some(&NetworkError { err: plain("the answer made no sense") }.into())));
}

#[test]
fn errors_is_compares_the_texts_along_the_whole_chain() {
    let inner = plain("rest client is closed");
    let wrapped = inner.context("outer");
    assert!(storage_errors_is(&wrapped, &"rest client is closed"));
    assert!(!storage_errors_is(&wrapped, &"something else"));
}
