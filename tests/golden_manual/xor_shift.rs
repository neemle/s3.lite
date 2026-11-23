use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_ports::cmd::*;
use s3lite_metacache::cmd::*;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;

// ---- byte-safe strings ----

/// deterministic xorshift generator for the pseudo random inputs
pub(super) struct XorShift {
    pub(super) state: u64,
}

impl XorShift {
pub(super) fn next_value(&mut self) -> u64 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        self.state
    }
}
