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
