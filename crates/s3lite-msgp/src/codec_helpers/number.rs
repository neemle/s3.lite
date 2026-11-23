use crate::codec_helpers::Wide;

/// A primitive number a wire reader produces or a Rust field holds; the conversion between two of them is `as`.
pub trait Number: Copy {
    fn widen(self) -> Wide;
    fn narrow(wide: Wide) -> Self;
}
