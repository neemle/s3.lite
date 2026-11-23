use std::fmt::Write as _;

/// format_g - strconv 'g' with the shortest digits: %e when the exponent is < -4 or >= 6 (the shortest form uses
/// precision 6 for this decision), else %f.
pub(super) fn format_g(digits: &str, exp: i32) -> String {
    if !(-4..6).contains(&exp) {
        let mut mantissa = digits[..1].to_string();
        if digits.len() > 1 {
            mantissa.push('.');
            mantissa.push_str(&digits[1..]);
        }
        let sign = if exp < 0 { '-' } else { '+' };
        return format!("{}e{}{:02}", mantissa, sign, exp.abs());
    }
    if exp < 0 {
        return format!("0.{}{}", "0".repeat((-exp - 1) as usize), digits);
    }
    let int_len = exp as usize + 1;
    if digits.len() <= int_len {
        return format!("{}{}", digits, "0".repeat(int_len - digits.len()));
    }
    format!("{}.{}", &digits[..int_len], &digits[int_len..])
}

/// marshaler_err - encoding/json's MarshalerError text.
pub fn marshaler_err(ty: &str, inner: &str) -> String {
    format!("json: error calling MarshalJSON for type {}: {}", ty, inner)
}

/// pointer_token - a JSON pointer reference token (RFC 6901 escaping).
pub(super) fn pointer_token(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}

/// fold_eq - strings.EqualFold for the field name lookup (ASCII, plus the two non-ASCII runes folding to ASCII).
pub fn fold_eq(left: &str, right: &str) -> bool {
    fn fold(character: char) -> char {
        match character {
            '\u{212A}' => 'k',
            '\u{017F}' => 's',
            character => character.to_ascii_lowercase(),
        }
    }
    left.chars().map(fold).eq(right.chars().map(fold))
}

/// field_index - the struct field a JSON key selects: an exact name first, then a case-insensitive one.
pub fn field_index(names: &[&str], key: &str) -> Option<usize> {
    names.iter().position(|n| *n == key).or_else(|| names.iter().position(|n| fold_eq(n, key)))
}
