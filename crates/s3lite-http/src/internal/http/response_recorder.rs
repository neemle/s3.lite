//! What the HTTP statistics read of an answered request: its status and the time to its first byte.
use std::time::Duration;
use base64::Engine as _;

// ResponseStats - the status and the time to first byte of a response, as the front service knows them once the answer
// ended (it builds its replies as values, there is no writer that records into it).
pub struct ResponseStats {
    status_code: u16,
    ttfb: Duration,
}

impl ResponseStats {
    pub fn new(status_code: u16, ttfb: Duration) -> ResponseStats {
        ResponseStats { status_code, ttfb }
    }

    // StatusCode is the status code of the answer.
    pub fn status_code(&self) -> u16 {
        self.status_code
    }

    // TTFB of the request.
    pub fn ttfb(&self) -> Duration {
        self.ttfb
    }
}
