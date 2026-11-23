use tokio_util::sync::CancellationToken;

// net.Conn.Close() equivalent for a connection that is owned (borrowed) by the read/write loops.
#[derive(Clone)]
pub(crate) struct ConnHandle {
    pub close_ch: CancellationToken,
}

impl ConnHandle {
pub fn new() -> ConnHandle {
        ConnHandle { close_ch: CancellationToken::new() }
    }

pub fn close(&self) {
        self.close_ch.cancel();
    }
}
