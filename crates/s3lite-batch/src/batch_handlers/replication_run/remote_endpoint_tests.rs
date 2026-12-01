use super::*;
use crate::{BatchJobReplicateCredentials, BatchJobReplicateSource, BatchJobReplicateTarget};

fn source() -> BatchJobReplicateSource {
    BatchJobReplicateSource { endpoint: "https://source.example.com".to_string(), path: "path".to_string(), creds: BatchJobReplicateCredentials { access_key: "AKSOURCE".to_string(), secret_key: "ssecrel".to_string(), session_token: "ssource".to_string(), ..Default::default() }, ..Default::default() }
}

fn target() -> BatchJobReplicateTarget {
    BatchJobReplicateTarget { endpoint: "http://target.example.com".to_string(), path: "virtual".to_string(), creds: BatchJobReplicateCredentials { access_key: "AKTARGET".to_string(), secret_key: "tsecret".to_string(), session_token: String::new(), ..Default::default() }, ..Default::default() }
}

#[test]
fn the_remote_end_of_a_pull_is_its_source_and_of_a_push_is_its_target() {
    let from = source();
    let into = target();

    let remote = RemoteEndpoint::of_source(&from);
    assert_eq!(remote.endpoint, "https://source.example.com", "a pull reads its objects over the endpoint of the source");
    assert_eq!(remote.path_style, "path", "the lookup style of the remote end is the one its section names");
    assert_eq!(remote.credentials.access_key, "AKSOURCE");
    assert_eq!(remote.credentials.session_token, "ssource", "a source credential may carry a session token");

    let remote = RemoteEndpoint::of_target(&into);
    assert_eq!(remote.endpoint, "http://target.example.com", "a push writes its objects over the endpoint of the target");
    assert_eq!(remote.path_style, "virtual");
    assert_eq!(remote.credentials.access_key, "AKTARGET");
    assert_eq!(remote.credentials.session_token, "", "a target credential without a session token stays empty")
}
