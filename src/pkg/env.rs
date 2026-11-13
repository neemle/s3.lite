//! silo-pkg shim `env` (owner: G5) -- github.com/pgsty/silo-pkg/v3/env
//!
//! Environment lookup helpers. Silo keeps the `MINIO_*` interface and additionally
//! honours `SILO_*` aliases (the exact key wins, the alias is the fallback).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use crate::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};

static envOff: AtomicBool = AtomicBool::new(false);
static setEnvMutex: parking_lot::Mutex<()> = parking_lot::const_mutex(());

const minioPrefix: &str = "MINIO_";
const siloPrefix: &str = "SILO_";

/// SetEnvOn - turns on looking up environment for the Get/Lookup helpers.
pub fn SetEnvOn() {
    envOff.store(false, Ordering::SeqCst);
}

/// SetEnvOff - turns off looking up environment (values are not merged from env).
pub fn SetEnvOff() {
    envOff.store(true, Ordering::SeqCst);
}

/// LockSetEnv - serializes callers that toggle SetEnvOn/SetEnvOff. Drop the returned guard to unlock.
pub fn LockSetEnv() -> parking_lot::MutexGuard<'static, ()> {
    setEnvMutex.lock()
}

fn aliasOf(key: &str) -> Option<String> {
    if let Some(rest) = key.strip_prefix(minioPrefix) {
        return Some(format!("{}{}", siloPrefix, rest));
    }
    if let Some(rest) = key.strip_prefix(siloPrefix) {
        return Some(format!("{}{}", minioPrefix, rest));
    }
    None
}

fn rawLookup(key: &str) -> Option<String> {
    if envOff.load(Ordering::SeqCst) {
        return None;
    }
    if let Some(v) = std::env::var_os(key) {
        return Some(v.to_string_lossy().into_owned());
    }
    if let Some(alias) = aliasOf(key) {
        if let Some(v) = std::env::var_os(&alias) {
            return Some(v.to_string_lossy().into_owned());
        }
    }
    None
}

/// IsSet returns if the given env key is set.
pub fn IsSet(key: &str) -> bool {
    rawLookup(key).is_some()
}

/// Get retrieves the value of the environment variable named by the key. If the variable
/// is empty/unset (or remote lookup failed), the default value is returned.
pub fn Get(key: &str, defaultValue: &str) -> String {
    match LookupEnv(key) {
        Ok((v, _, _)) if !v.is_empty() => v,
        _ => defaultValue.to_string(),
    }
}

/// GetInt retrieves an integer environment variable, returning the default if not set.
pub fn GetInt(key: &str, defaultValue: i64) -> Result<i64> {
    let v = Get(key, "");
    if v.is_empty() {
        return Ok(defaultValue);
    }
    match v.trim().parse::<i64>() {
        Ok(n) => Ok(n),
        Err(e) => Err(anyhow!("strconv.Atoi: parsing {:?}: {}", v, e)),
    }
}

/// LookupEnv returns (value, user, password). Plain environment values return empty
/// user/password; values of the form `env://<url>` refer to a remote lookup.
pub fn LookupEnv(key: &str) -> Result<(String, String, String)> {
    let v = match rawLookup(key) {
        None => return Ok((String::new(), String::new(), String::new())),
        Some(v) => v,
    };
    if v.starts_with("env://") {
        // TODO(port): remote environment lookup (env://http(s)://host/path) is not implemented.
        return Err(anyhow!("remote environment lookup {:?} is not supported", key));
    }
    Ok((v, String::new(), String::new()))
}

/// List all environment variable names with the given prefix. SILO_ aliases are
/// reported under their MINIO_ name when the prefix is a MINIO_ prefix (and vice versa).
pub fn List(prefix: &str) -> Vec<String> {
    if envOff.load(Ordering::SeqCst) {
        return Vec::new();
    }
    let aliasPrefix = aliasOf(prefix);
    // family of the requested prefix, used to translate alias names back.
    let (fam, aliasFam) = if prefix.starts_with(minioPrefix) {
        (minioPrefix, siloPrefix)
    } else {
        (siloPrefix, minioPrefix)
    };
    let mut out: Vec<String> = Vec::new();
    for (k, _) in std::env::vars_os() {
        let k = k.to_string_lossy().into_owned();
        if k.starts_with(prefix) {
            out.push(k);
        } else if let Some(ap) = &aliasPrefix {
            if k.starts_with(ap.as_str()) {
                out.push(format!("{}{}", fam, &k[aliasFam.len()..]));
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// RegisterGlobalCAs registers root CAs used by remote environment lookups.
// TODO(port): remote env lookups are not supported yet, so the CAs are not used.
pub fn RegisterGlobalCAs<T: ?Sized>(_rootCAs: &T) {}
