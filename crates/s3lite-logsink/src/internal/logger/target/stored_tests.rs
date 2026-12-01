use super::existing_only;
use std::io::{self, ErrorKind};

#[test]
fn store_replay_skips_a_missing_entry_and_propagates_other_failures() {
    let removed = Err(io::Error::from(ErrorKind::NotFound).into());
    let unreadable = Err(io::Error::from(ErrorKind::PermissionDenied).into());
    let invalid = Err(anyhow::anyhow!("invalid JSON in queue"));

    assert_eq!(existing_only(Ok("stored")).unwrap(), Some("stored"));
    assert_eq!(existing_only::<&str>(removed).unwrap(), None);
    let error = existing_only::<&str>(unreadable).unwrap_err();
    assert_eq!(
        error.downcast_ref::<io::Error>().unwrap().kind(),
        ErrorKind::PermissionDenied
    );
    assert_eq!(
        existing_only::<&str>(invalid).unwrap_err().to_string(),
        "invalid JSON in queue"
    );
}
