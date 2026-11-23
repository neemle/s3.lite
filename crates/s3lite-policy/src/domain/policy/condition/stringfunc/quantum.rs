
/// Quantum - up to four base64 symbols read from the input: their values, how many there were and where the
/// input went on (and whether garbage follows the padding).
pub(super) struct Quantum {
    pub(super) dbuf: [u32; 4],
    pub(super) dlen: usize,
    pub(super) si: usize,
    pub(super) trailing: Option<usize>,
}
