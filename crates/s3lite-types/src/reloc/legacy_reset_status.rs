//! The mark a replication reset left on an object before the marks were kept per target: `X-<name>-Replication-Reset-Status`.
//! It is a stored name, so it exists in the two spellings a volume can hold: the product's (`s3lite`) and the one of the vendor
//! name the server runs with. It is the server's own bookkeeping and is never sent to a client.
use s3lite_kernel::domain::kernel::vendor::{Vendor, DEFAULT_VENDOR};
use std::collections::HashMap;

const SUFFIX: &str = "-replication-reset-status";

/// The key the product's own spelling stores the mark under (what [`legacy_reset_status_key`] gives the default profile).
const NATIVE_KEY: &str = "X-S3lite-Replication-Reset-Status";

/// The key under which a server of `vendor` stores the mark, header-canonical.
pub fn legacy_reset_status_key(vendor: &Vendor) -> String {
    format!("{}Replication-Reset-Status", vendor.header_prefix_canonical())
}

/// The mark an object carries, whichever of the two spellings its volume holds: the one of `vendor` first (a volume of the
/// original server), then the product's (its own volume, and the native volume a profile falls back to). A volume holds one
/// of them; the lookup does not need to know which volume it is.
pub fn legacy_reset_status<'a>(vendor: &Vendor, user_defined: &'a HashMap<String, String>) -> Option<&'a String> {
    // On the native profile the two spellings are one: a single lookup, of a key that is not built.
    if vendor.is_default() {
        return user_defined.get(NATIVE_KEY);
    }
    user_defined.get(&legacy_reset_status_key(vendor)).or_else(|| user_defined.get(NATIVE_KEY))
}

/// Whether `key` is the mark in either spelling, in any letter case (a client must never get it back as a header).
pub fn is_legacy_reset_status_key(vendor: &Vendor, key: &str) -> bool {
    let Some(body) = key.get(..2).filter(|lead| lead.eq_ignore_ascii_case("x-")).map(|_| &key[2..]) else {
        return false;
    };
    let Some(split) = body.len().checked_sub(SUFFIX.len()).filter(|split| body.is_char_boundary(*split)) else {
        return false;
    };
    let (name, suffix) = body.split_at(split);
    suffix.eq_ignore_ascii_case(SUFFIX) && (name.eq_ignore_ascii_case(DEFAULT_VENDOR) || (!vendor.is_default() && name.eq_ignore_ascii_case(vendor.name())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compat() -> Vendor {
        Vendor::new("older").unwrap()
    }

    #[test]
    fn the_native_key_is_the_one_of_the_default_profile() {
        assert_eq!(NATIVE_KEY, legacy_reset_status_key(&Vendor::default()));
    }

    #[test]
    fn the_mark_is_found_in_the_spelling_of_the_volume() {
        let compat = compat();
        let original = HashMap::from([("X-Older-Replication-Reset-Status".to_string(), "2024;a".to_string())]);
        let native = HashMap::from([("X-S3lite-Replication-Reset-Status".to_string(), "2024;b".to_string())]);
        assert_eq!(legacy_reset_status(&compat, &original).map(String::as_str), Some("2024;a"));
        assert_eq!(legacy_reset_status(&compat, &native).map(String::as_str), Some("2024;b"), "the native volume a profile fell back to");
        assert_eq!(legacy_reset_status(&Vendor::default(), &native).map(String::as_str), Some("2024;b"));
        assert_eq!(legacy_reset_status(&Vendor::default(), &original), None, "the product's profile has no mark of another name");
        assert_eq!(legacy_reset_status(&compat, &HashMap::new()), None);
    }

    #[test]
    fn the_mark_of_either_spelling_is_never_a_response_header() {
        let compat = compat();
        for key in ["X-Older-Replication-Reset-Status", "x-older-replication-reset-status", "X-S3LITE-REPLICATION-RESET-STATUS", "x-s3lite-Replication-reset-status"] {
            assert!(is_legacy_reset_status_key(&compat, key), "{key}");
        }
        for key in ["X-Older-Replication-Reset-Status", "x-OLDER-replication-reset-status"] {
            assert!(!is_legacy_reset_status_key(&Vendor::default(), key), "{key}: the default profile has no such name");
        }
        for key in ["X-Other-Replication-Reset-Status", "X-Older-Replication-Reset-Statu", "Replication-Reset-Status", "x", "x-", "\u{e9}-replication-reset-status", "X-\u{e9}ler-Replication-Reset-Status", "etag"] {
            assert!(!is_legacy_reset_status_key(&compat, key), "{key}");
        }
    }
}
