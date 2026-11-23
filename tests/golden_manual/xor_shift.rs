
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
