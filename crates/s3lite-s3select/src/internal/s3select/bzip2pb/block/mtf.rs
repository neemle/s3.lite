/// moveToFrontDecoder
pub(super) struct Mtf(pub(super) Vec<u8>);

impl Mtf {
pub(super) fn decode(&mut self, n: usize) -> u8 {
        let value = self.0[n];
        self.0.copy_within(0..n, 1);
        self.0[0] = value;
        value
    }
}
