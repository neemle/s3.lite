//! What the readers do with short, mistyped, overflowing and hostile input: every failure is an error value with the
//! tinylib message, never a panic and never an allocation from an unchecked count.

macro_rules! assert_short_at_every_cut {
    ($encoded:expr, $read:expr) => {{
        let encoded: &[u8] = $encoded;
        assert_short_at_every_cut_with(encoded, |bytes: &[u8]| $read(bytes).map(drop));
    }};
}

mod constants;
mod assert_short;
mod are_map;

