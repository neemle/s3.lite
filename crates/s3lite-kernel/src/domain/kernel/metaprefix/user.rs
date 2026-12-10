//! The prefix of user metadata keys: `x-amz-meta-*` for every server, and the one of the vendor name besides it.
use super::{DEFAULT_VENDOR, MetaPrefix, Vendor};

/// The prefix of user metadata keys in the product's own names (lower case, header-canonical): what a client sends and gets.
const USER_META_LOGICAL: (&str, &str) = ("x-s3lite-meta-", "X-S3lite-Meta-");

/// `key` split at a user metadata prefix `x-<name>-meta-` of any vendor name but `amz`, in any letter case: the name, whether the
/// prefix is in header-canonical spelling, and the rest of the key.
fn split_user(key: &str) -> Option<(&str, bool, &str)> {
    const MARK: &str = "-meta-";
    let (lead, body) = key.split_at_checked(2)?;
    let (name, tail) = body.split_at(body.find('-')?);
    let (mark, rest) = tail.split_at_checked(MARK.len())?;
    let named = !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric()) && !name.eq_ignore_ascii_case("amz");
    if !named || !lead.eq_ignore_ascii_case("x-") || !mark.eq_ignore_ascii_case(MARK) {
        return None;
    }
    Some((name, lead == "X-", rest))
}

impl MetaPrefix {
    /// The prefix of user metadata keys in the lower-case and the header-canonical spelling.
    fn user_prefixes(self) -> (&'static str, &'static str) {
        self.user_of().map_or(USER_META_LOGICAL, |spelling| (&spelling.user_lower, &spelling.user_canonical))
    }

    /// The prefix a user metadata `key` takes under this one, keeping the case style, and the rest of the key; none for a key that
    /// stays as it is. Only the two spellings that exist are translated: the product's `x-s3lite-meta-*` and the one of the vendor
    /// name the server runs with. `x-amz-meta-*` and the spelling of any other name are not user metadata of this server.
    pub(super) fn rewrite_user<'k>(self, vendor: &Vendor, key: &'k str) -> Option<(&'static str, &'k str)> {
        let (name, canonical, rest) = split_user(key)?;
        if !name.eq_ignore_ascii_case(DEFAULT_VENDOR) && (vendor.is_default() || !name.eq_ignore_ascii_case(vendor.name())) {
            return None;
        }
        let (lower, upper) = self.user_prefixes();
        let prefix = if canonical { upper } else { lower };
        (!key.starts_with(prefix)).then_some((prefix, rest))
    }
}
