use s3lite_time::Timestamp;

#[derive(Debug, Clone, Default)]
pub struct BucketConfigState {
    pub data: Vec<u8>,
    pub key: Vec<u8>,
    pub at: Timestamp,
    pub real: bool,
    pub valid: bool,
}

impl BucketConfigState {
pub fn candidate(&self) -> bool {
        self.valid && (self.real || !self.data.is_empty())
    }

// The order of two states of one file: a valid state beats an invalid one, a real change beats a baseline,
    // later source time beats earlier, and at equal source time a real deletion wins (it prevents resurrection).
    pub fn ordering(&self, other: &Self) -> std::cmp::Ordering {
        self.valid.cmp(&other.valid)
            .then(self.real.cmp(&other.real))
            .then_with(|| if self.real { self.at.cmp(&other.at).then(self.data.is_empty().cmp(&other.data.is_empty())) } else { std::cmp::Ordering::Equal })
            .then_with(|| self.key.cmp(&other.key))
    }
}
