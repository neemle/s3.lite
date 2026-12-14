//! Which metadata keys are read as the server's own.

use crate::naming::DEFAULT_VENDOR;
use s3lite_stored_model::StoredNames;

/// The vendor name and the rest of a key of the form `x-<name>-<kind><rest>`, in any letter case.
fn reserved<'key>(key: &'key str, kind: &str) -> Option<(&'key str, &'key str)> {
    let (start, after) = key.split_at_checked(2)?;
    let (name, tail) = after.split_once('-')?;
    let (word, rest) = tail.split_at_checked(kind.len())?;
    let plain = !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric());
    let formed = start.eq_ignore_ascii_case("x-") && word.eq_ignore_ascii_case(kind);
    (plain && formed).then_some((name, rest))
}

/// The default name, or the vendor name in use.
fn own(names: &StoredNames, name: &str) -> bool {
    name.eq_ignore_ascii_case(DEFAULT_VENDOR) || name.eq_ignore_ascii_case(&names.vendor)
}

/// The default naming takes the internal keys of every vendor name, another naming only its own and the default.
pub(crate) fn internal_name<'key>(names: &StoredNames, key: &'key str) -> Option<&'key str> {
    let (name, rest) = reserved(key, "internal-")?;
    let every = names.vendor == DEFAULT_VENDOR;
    (every || own(names, name)).then_some(rest)
}

pub(crate) fn user_name<'key>(names: &StoredNames, key: &'key str) -> Option<&'key str> {
    let (name, rest) = reserved(key, "meta-")?;
    own(names, name).then_some(rest)
}
