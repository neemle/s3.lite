//! Names of environment variables: one place that knows the spellings.
//!
//! `S3LITE_*` is the primary spelling of every variable the process reads, and `SILO_X` is a legacy alias of `S3LITE_X` (the
//! underscore-led debug switches too: `_SILO_X` is `_S3LITE_X`). When both are set the first non-blank one in the order
//! `S3LITE_`, `SILO_` wins; a blank value (empty or white space) counts as unset, as in `pkg::env`. The names do not depend on
//! the vendor name of the deployment (see [`crate::domain::kernel::vendor`]), which only selects the names of stored data.
//!
//! Every reader goes through this module (`pkg::env::{Get, LookupEnv, List}` for the lookups of the config subsystems, the
//! functions below for the code that cannot use `pkg::env`), so a new variable is spelled once, with the primary prefix, and
//! the aliases follow without a table: the mapping is the prefix swap, it covers names that are only known at run time
//! (`S3LITE_NOTIFY_WEBHOOK_ENABLE_<target>`) and the names derived from a subsystem and a key.
//!
//! The deprecation notice ([`legacy_warning`]) lists the NAMES of the legacy variables that are set, never a value.
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};

/// What the tests say the environment holds. Changing the environment of a running process is a race with every reader of it
/// in C code (the resolver, the TLS library), which crashes a test process that runs many tests in threads; a test sets a value
/// here instead, and every reader of this module sees it before the process environment. `None` is a variable that is unset.
static OVERRIDES: parking_lot::Mutex<BTreeMap<String, Option<OsString>>> = parking_lot::Mutex::new(BTreeMap::new());

/// Mutates an exact process environment spelling, including webhook cache keys and the startup timezone.
// FIXME: Audit that the environment access only happens in single-threaded code.
pub(crate) const WRITE_PROCESS_VALUE: fn(&str, &OsStr) = |name, value| unsafe { std::env::set_var(name, value) };
const REMOVE_PROCESS_VALUE: fn(&str) = |name| unsafe { std::env::remove_var(name) };

/// Sets (`Some`) or hides (`None`) the variable `name` for the readers of this module, without touching the process environment.
/// The spelling is exact: the readers ask for every spelling of a variable in turn.
pub fn override_var(name: &str, value: Option<&str>) {
    OVERRIDES.lock().insert(name.to_string(), value.map(OsString::from));
}

/// Takes the override of one variable back: the process environment is what the readers see again.
pub fn drop_override(name: &str) {
    OVERRIDES.lock().remove(name);
}

/// Takes every override back.
pub fn clear_overrides() {
    OVERRIDES.lock().clear();
}

/// The value of the variable `name` as the process sees it: an override first, then the process environment.
fn read_os(name: &str) -> Option<OsString> {
    OVERRIDES.lock().get(name).cloned().unwrap_or_else(|| std::env::var_os(name))
}

/// Every variable as the process sees it (the environment with the overrides applied).
pub fn all_vars_os() -> Vec<(OsString, OsString)> {
    let mut all: BTreeMap<OsString, OsString> = std::env::vars_os().collect();
    for (name, value) in OVERRIDES.lock().iter() {
        match value {
            Some(value) => all.insert(OsString::from(name), value.clone()),
            None => all.remove(&OsString::from(name)),
        };
    }
    all.into_iter().collect()
}

/// The primary prefix of every variable of the process.
pub const PRIMARY_PREFIX: &str = "S3LITE_";
/// The prefix of the older product, the last legacy spelling.
const OLDER_PREFIX: &str = "SILO_";

/// The part of `name` after the prefix of one of the spellings, and the `_` that leads a debug switch (`""` or `"_"`).
fn split(name: &str) -> Option<(&str, &str)> {
    let (lead, body) = name.strip_prefix('_').map_or(("", name), |rest| ("_", rest));
    [PRIMARY_PREFIX, OLDER_PREFIX].into_iter().find_map(|prefix| body.strip_prefix(prefix)).map(|rest| (lead, rest))
}

/// The primary spelling of `name` (the name itself when it is not a legacy spelling or not a name of the family).
pub fn canonical(name: &str) -> Cow<'_, str> {
    match split(name) {
        Some((lead, rest)) if is_legacy(name) => Cow::Owned(format!("{lead}{PRIMARY_PREFIX}{rest}")),
        _ => Cow::Borrowed(name),
    }
}

/// Whether `name` carries a legacy prefix.
pub(crate) fn is_legacy(name: &str) -> bool {
    let body = name.strip_prefix('_').unwrap_or(name);
    body.starts_with(OLDER_PREFIX)
}

/// Every spelling of the variable `name` belongs to, primary first. A name of no family has only itself.
pub(crate) fn spellings(name: &str) -> Vec<String> {
    match split(name) {
        Some((lead, rest)) => [PRIMARY_PREFIX, OLDER_PREFIX].into_iter().map(|prefix| format!("{lead}{prefix}{rest}")).collect(),
        None => vec![name.to_string()],
    }
}

fn is_blank(value: &OsString) -> bool {
    value.to_string_lossy().trim().is_empty()
}

/// The spelling that carries the value of `name` and the value: the first non-blank one, else the first one that is set
/// (blank). The returned name is the one to quote when the value is fetched from a remote server or cached.
pub fn resolve(name: &str) -> Option<(String, OsString)> {
    first_set(spellings(name))
}

fn first_set(spellings: Vec<String>) -> Option<(String, OsString)> {
    let set: Vec<(String, OsString)> = spellings.into_iter().filter_map(|n| read_os(&n).map(|value| (n, value))).collect();
    let first_blank = set.first().cloned();
    set.into_iter().find(|(_, value)| !is_blank(value)).or(first_blank)
}

/// The value of the variable `name` under any of its spellings.
pub fn var_os(name: &str) -> Option<OsString> {
    resolve(name).map(|(_, value)| value)
}

/// The value of the variable `name` under any of its spellings, when it is valid UTF-8.
pub fn var(name: &str) -> Option<String> {
    var_os(name).and_then(|value| value.into_string().ok())
}

/// Sets the variable under its primary spelling (so it wins over a legacy spelling inherited from the shell).
pub fn set_var(name: &str, value: impl AsRef<OsStr>) {
    let mut write = WRITE_PROCESS_VALUE;
    set_var_with(name, value.as_ref(), &|key| std::env::var_os(key), &mut write);
}

fn set_var_with(name: &str, value: &OsStr, read: &dyn Fn(&str) -> Option<OsString>, write: &mut dyn FnMut(&str, &OsStr)) {
    let primary = canonical(name);
    // The environment of a process that runs threads is changed only when it has to be: a call that changes nothing would
    // still race with the readers of the environment that are not Rust.
    if read(&primary).as_deref() != Some(value) {
        write(&primary, value);
    }
    // a variable a test overrides keeps following what the process sets
    if let Some(slot) = OVERRIDES.lock().get_mut(primary.as_ref()) {
        *slot = Some(value.to_os_string());
    }
}

/// Removes the variable under every spelling.
pub fn remove_var(name: &str) {
    let mut remove = REMOVE_PROCESS_VALUE;
    remove_var_with(name, &|key| std::env::var_os(key).is_some(), &mut remove);
}

fn remove_var_with(name: &str, is_set: &dyn Fn(&str) -> bool, remove: &mut dyn FnMut(&str)) {
    let names = spellings(name);
    // (a spelling that is not set is left alone, for the reason given in `set_var`)
    for n in names.iter().filter(|n| is_set(n)) {
        remove(n);
    }
    // a variable a test overrides is removed for the readers too
    let mut overrides = OVERRIDES.lock();
    for n in names {
        if let Some(slot) = overrides.get_mut(&n) {
            *slot = None;
        }
    }
}

/// The legacy variables in use: `used` are read, `shadowed` are set but ignored because the primary spelling is set too.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct LegacyUse {
    pub used: Vec<String>,
    pub shadowed: Vec<String>,
}

/// Scans the process environment (names only) and `from_files`, the names of a config environment file: its entries are
/// stored under their primary spelling, so the legacy name only survives in the caller's list.
pub fn legacy_use(from_files: &[String]) -> LegacyUse {
    let mut out = LegacyUse::default();
    let noted: BTreeSet<String> = from_files.iter().filter(|n| is_legacy(n)).cloned().collect();
    let names: BTreeSet<String> = all_vars_os().into_iter().filter_map(|(k, _)| k.into_string().ok()).filter(|k| is_legacy(k)).collect();
    for name in names.union(&noted) {
        let primary = canonical(name);
        let primary_set = read_os(primary.as_ref()).is_some_and(|value| !is_blank(&value));
        if primary_set && !noted.contains(name) {
            out.shadowed.push(name.clone());
        } else {
            out.used.push(name.clone());
        }
    }
    out
}

fn primary_list(names: &[String]) -> String {
    names.iter().map(|n| canonical(n).into_owned()).collect::<Vec<_>>().join(", ")
}

/// The text of the deprecation notice for `u`, `None` when no legacy variable is set. Names only, never values.
pub(crate) fn legacy_warning_text(usage: &LegacyUse) -> Option<String> {
    if usage.used.is_empty() && usage.shadowed.is_empty() {
        return None;
    }
    let mut message = String::from("Deprecated environment variable names are in use");
    if !usage.used.is_empty() {
        message.push_str(&format!(": {} (rename to {})", usage.used.join(", "), primary_list(&usage.used)));
    }
    if !usage.shadowed.is_empty() {
        message.push_str(&format!("; ignored because the {PRIMARY_PREFIX} name is set too: {}", usage.shadowed.join(", ")));
    }
    message.push_str(&format!(". The {PRIMARY_PREFIX} name wins when several spellings are set; the old names stay accepted as aliases."));
    Some(message)
}

/// The variables a vendor's own server read its root credential from (`<VENDOR>_ROOT_USER` and so on), and the pointer to the
/// environment file that may hold them (`<VENDOR>_CONFIG_ENV_FILE`). They are not read any more.
const RETIRED_ROOT_SETTINGS: [&str; 9] = [
    "ROOT_USER", "ROOT_PASSWORD", "ROOT_USER_FILE", "ROOT_PASSWORD_FILE", "ACCESS_KEY", "SECRET_KEY", "ACCESS_KEY_FILE", "SECRET_KEY_FILE",
    "CONFIG_ENV_FILE",
];

/// The names (never the values) of the root credential variables of `vendor`'s own server that are set, and of its environment
/// file pointer (the file itself is never opened). Nothing for the default profile: it has no other server whose variables could
/// be meant.
pub fn retired_root_settings(vendor: &crate::domain::kernel::vendor::Vendor) -> Vec<String> {
    if vendor.is_default() {
        return Vec::new();
    }
    let prefix = format!("{}_", vendor.name().to_ascii_uppercase());
    RETIRED_ROOT_SETTINGS
        .iter()
        .map(|setting| format!("{prefix}{setting}"))
        .filter(|name| read_os(name).is_some_and(|value| !is_blank(&value)))
        .collect()
}

/// The deprecation notice for the legacy variables in use (the startup logs it once), `None` when there is none.
pub fn legacy_warning(from_files: &[String]) -> Option<String> {
    legacy_warning_text(&legacy_use(from_files))
}

#[cfg(test)]
#[path = "envname_tests.rs"]
mod tests;
