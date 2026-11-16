//! `toStorageErr` / `isNetworkError`: how the error of one remote call becomes the typed storage error of the caller.
use s3lite_errkit::WireCode;
use s3lite_grid::internal::grid;
use s3lite_http::internal::rest::NetworkError;
use s3lite_rpc_client::cmd::{isNetworkError, storageErrorsIs, toStorageErr};
use s3lite_rpc_proto::cmd::AuthTokenError;
use s3lite_types::cmd::StorageError;
use s3lite_types::domain::types::PeerError;

fn plain(text: &str) -> anyhow::Error {
    anyhow::anyhow!("{}", text)
}

fn refused() -> anyhow::Error {
    let io = std::io::Error::from(std::io::ErrorKind::ConnectionRefused);
    NetworkError {
        Err: anyhow::Error::new(io),
    }
    .into()
}

#[test]
fn every_storage_error_text_maps_back_to_its_variant() {
    for want in StorageError::ALL {
        let got = toStorageErr(plain(&want.to_string()));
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
        let got = toStorageErr(plain(&want.to_string()));
        assert_eq!(s3lite_errkit::find::<_, PeerError>(&got), Some(want), "text of {want:?}");
    }
    for want in AuthTokenError::ALL {
        let got = toStorageErr(plain(&want.to_string()));
        assert_eq!(s3lite_errkit::find::<_, AuthTokenError>(&got), Some(want), "text of {want:?}");
    }
}

#[test]
fn transport_failures_become_a_missing_drive() {
    let refused = toStorageErr(refused());
    assert_eq!(
        s3lite_errkit::find::<_, StorageError>(&refused),
        Some(&StorageError::DiskNotFound)
    );
    let down = toStorageErr(plain(&grid::errDisconnected().to_string()));
    assert_eq!(s3lite_errkit::find::<_, StorageError>(&down), Some(&StorageError::DiskNotFound));
    let unknown_handler = toStorageErr(plain(&grid::MuxProtoError::UnknownHandler.to_string()));
    assert_eq!(
        s3lite_errkit::find::<_, StorageError>(&unknown_handler),
        Some(&StorageError::InconsistentDisk)
    );
}

#[test]
fn eof_texts_become_an_unexpected_eof_io_error() {
    for text in ["EOF", "unexpected EOF"] {
        let io = toStorageErr(plain(text))
            .downcast::<std::io::Error>()
            .expect("an io error");
        assert_eq!(io.kind(), std::io::ErrorKind::UnexpectedEof, "{text}");
    }
}

#[test]
fn unknown_texts_are_returned_unchanged() {
    let err = toStorageErr(plain("some other peer failure"));
    assert!(s3lite_errkit::find::<_, StorageError>(&err).is_none());
    assert_eq!(err.to_string(), "some other peer failure");
}

#[test]
fn network_errors_are_recognised_by_kind_and_by_the_server_closed_texts() {
    assert!(!isNetworkError(None));
    assert!(isNetworkError(Some(&refused())));
    assert!(isNetworkError(Some(&plain("Post \"http://x\": http: Server closed"))));
    assert!(isNetworkError(Some(&plain("server closed idle connection"))));
    assert!(isNetworkError(Some(&plain(&grid::errDisconnected().to_string()))));
    assert!(!isNetworkError(Some(&plain("file not found"))));
}

#[test]
fn errors_is_compares_the_texts_along_the_whole_chain() {
    let inner = plain("rest client is closed");
    let wrapped = inner.context("outer");
    assert!(storageErrorsIs(&wrapped, &"rest client is closed"));
    assert!(!storageErrorsIs(&wrapped, &"something else"));
}
