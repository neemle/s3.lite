use super::BucketTarget;
use crate::Credentials;

#[test]
fn a_listed_replication_target_omits_its_secret_and_session_token() {
    let target = BucketTarget {
        endpoint: "replica.example:9000".into(),
        target_bucket: "replica".into(),
        credentials: Credentials {
            access_key: "replication-user".into(),
            secret_key: "test-secret".into(),
            session_token: "test-session-token".into(),
            ..Default::default()
        },
        ..Default::default()
    };

    let listed = serde_json::to_value(target.duplicate()).unwrap();
    let credentials = listed["credentials"].as_object().unwrap();
    assert_eq!(credentials["accessKey"], "replication-user");
    assert!(!credentials.contains_key("secretKey"));
    assert!(!credentials.contains_key("sessionToken"));
    assert_eq!(listed["endpoint"], "replica.example:9000");
    assert_eq!(listed["targetbucket"], "replica");

    let stored = serde_json::to_value(&target).unwrap();
    assert_eq!(stored["credentials"]["secretKey"], "test-secret");
    assert_eq!(stored["credentials"]["sessionToken"], "test-session-token");
}
