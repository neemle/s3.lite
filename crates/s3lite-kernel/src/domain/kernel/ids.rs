//! Short opaque identifiers: a v4 UUID rendered in base57 (22 characters, no look-alike letters), the
//! alphabet and digit order of the `shortuuid` library so ids read the same as those minted by the
//! reference peers.

const ALPHABET: &[u8; 57] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

/// Number of base57 digits that hold 128 bits.
const ENCODED_LEN: usize = 22;

/// A fresh random identifier, 22 characters of base57.
pub fn short_uuid() -> String {
    encode_base57(uuid::Uuid::new_v4().as_u128())
}

/// Encodes `value` as base57, least-significant digit first, padded to 22 characters.
pub(crate) fn encode_base57(mut value: u128) -> String {
    let base = ALPHABET.len() as u128;
    let mut out = String::with_capacity(ENCODED_LEN);
    while value > 0 {
        out.push(char::from(ALPHABET[(value % base) as usize]));
        value /= base;
    }
    while out.len() < ENCODED_LEN {
        out.push(char::from(ALPHABET[0]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_is_all_first_digit() {
        assert_eq!(encode_base57(0), "2".repeat(22));
    }

    #[test]
    fn low_digit_comes_first() {
        assert_eq!(&encode_base57(57 * 5 + 1)[..2], "37");
    }

    #[test]
    fn max_fits_in_22_digits() {
        assert_eq!(encode_base57(u128::MAX).len(), 22);
    }

    #[test]
    fn fresh_ids_are_distinct_and_in_alphabet() {
        let (first, second) = (short_uuid(), short_uuid());
        assert_ne!(first, second);
        assert!(first.bytes().all(|character| ALPHABET.contains(&character)));
    }
}
