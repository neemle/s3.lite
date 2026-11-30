//! The credentials and the path style a replication job definition accepts.
#![warn(unused_must_use)]
use super::*;

#[test]
fn credentials_are_set_as_soon_as_one_of_the_three_is_named() {
    assert!(BatchJobReplicateCredentials::default().empty(), "a source without credentials reads the local bucket");
    assert!(!BatchJobReplicateCredentials { access_key: "remote-key".to_string(), ..Default::default() }.empty());
    assert!(!BatchJobReplicateCredentials { secret_key: "remote-secret".to_string(), ..Default::default() }.empty());
    assert!(!BatchJobReplicateCredentials { session_token: "remote-token".to_string(), ..Default::default() }.empty(), "a session token alone is still a credential");
}

#[test]
fn the_credentials_of_a_remote_source_have_to_be_usable_as_an_access_key() {
    BatchJobReplicateCredentials { access_key: "remote-key".to_string(), secret_key: "remote-secret".to_string(), ..Default::default() }.ensure_valid().expect("a pair the server would accept for an account");

    for (access_key, secret_key) in [("", "remote-secret"), ("remote-key", ""), ("k", "remote-secret"), ("remote-key", "short")] {
        let error = BatchJobReplicateCredentials { access_key: access_key.to_string(), secret_key: secret_key.to_string(), ..Default::default() }.ensure_valid().unwrap_err();
        assert!(error.downcast_ref::<RequestError>().is_some(), "a definition the server could never sign with is refused as a bad argument: {error}");
    }
}

#[test]
fn the_path_style_of_a_target_is_one_of_the_three_the_signer_knows() {
    for path in ["", "on", "off", "auto"] {
        assert!(BatchJobReplicateTarget { path: path.to_string(), ..Default::default() }.valid_path(), "{path} is a path style the signer has");
    }
    assert!(!BatchJobReplicateTarget { path: "sometimes".to_string(), ..Default::default() }.valid_path());
}

#[test]
fn the_path_style_of_a_source_is_one_of_the_three_the_signer_knows() {
    for path in ["", "on", "off", "auto"] {
        assert!(BatchJobReplicateSource { path: path.to_string(), ..Default::default() }.valid_path(), "{path} is a path style the signer has");
    }
    assert!(!BatchJobReplicateSource { path: "sometimes".to_string(), ..Default::default() }.valid_path());
}
