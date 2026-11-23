#[derive(Clone, Copy, Default)]
pub(super) struct Node {
    pub(super) left: u16,
    pub(super) right: u16,
    pub(super) left_value: u16,
    pub(super) right_value: u16,
}

impl Node {
// the child and the leaf value on the side of `bit` (1 = left)
    pub(super) fn pick(&self, bit: bool) -> (u16, u16) {
        if bit {
            (self.left, self.left_value)
        } else {
            (self.right, self.right_value)
        }
    }
}
