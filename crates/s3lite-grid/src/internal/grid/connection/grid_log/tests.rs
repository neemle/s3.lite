use super::*;

fn io(kind: std::io::ErrorKind) -> Error {
    Error::from(std::io::Error::from(kind)).context("ws read")
}

// A peer that merely went away is not worth a log line; a socket that is down is not either; anything else is.
#[test]
fn the_read_errors_of_a_peer_that_went_away_or_a_dead_socket_are_not_logged() {
    let ctx = Ctx::background();
    assert!(peer_went_away(&io(std::io::ErrorKind::UnexpectedEof)));
    assert!(peer_went_away(&Error::from(std::io::Error::other("EOF"))));
    assert!(!peer_went_away(&io(std::io::ErrorKind::InvalidData)));
    assert!(!peer_went_away(&anyhow!("no io error in here")));
    for err in [io(std::io::ErrorKind::UnexpectedEof), io(std::io::ErrorKind::ConnectionRefused), io(std::io::ErrorKind::InvalidData)] {
        log_read_error(&ctx, &err);
        log_unless_net_down(&ctx, "write", &err);
    }
}

// A connect that waits for its release goes on when the value turns true, however late the release comes: the wait has to be
// parked on the next change first, which the other tests only do when their task happens to start before the release is sent.
#[tokio::test]
async fn a_connect_that_waits_for_its_release_goes_on_when_the_value_turns_true() {
    let (release, hold) = tokio::sync::watch::channel(false);
    let mut waiting = Box::pin(wait_until_true(Some(hold)));
    assert!(futures::poll!(waiting.as_mut()).is_pending(), "nothing has released it yet");
    // a value that is still false is no release: the wait parks on the next change again
    release.send(false).unwrap();
    assert!(futures::poll!(waiting.as_mut()).is_pending(), "a false value releases nothing");
    release.send(true).unwrap();
    assert!(futures::poll!(waiting.as_mut()).is_ready(), "the release lets the connect go on");
}

// ... and so does the end of whoever could release it: a hold whose owner is gone is no hold, also for a wait that is parked.
#[tokio::test]
async fn a_connect_that_waits_for_its_release_goes_on_when_the_owner_of_the_hold_is_gone() {
    let (release, hold) = tokio::sync::watch::channel(false);
    let mut waiting = Box::pin(wait_until_true(Some(hold)));
    assert!(futures::poll!(waiting.as_mut()).is_pending(), "nothing has released it yet");
    drop(release);
    assert!(futures::poll!(waiting.as_mut()).is_ready(), "nobody is left to release it, so it does not wait");
}
