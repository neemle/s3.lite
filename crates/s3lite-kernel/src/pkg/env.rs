//! pkg shim `env` (owner: G5) -- pkg/env (env.go + web_env.go, v3.16.1)
//!
//! Environment lookup helpers, a port with one deliberate extension: the key is a variable of the `S3LITE_*` family and
//! every spelling of it is looked up (the primary one, then the legacy aliases, see `envname`; the first non-blank one
//! wins). Values returned by `Get` are whitespace trimmed, an empty value counts as unset
//! (`IsSet`), `LookupEnv` follows `env://` / `env+tls://` values to a remote server.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use hmac::KeyInit as _;
use crate::prelude::*;
use super::envname;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static envOff: AtomicBool = AtomicBool::new(false);
static setEnvMutex: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
static globalRootCAs: parking_lot::RwLock<Option<Vec<Vec<u8>>>> = parking_lot::RwLock::new(None);

const webEnvScheme: &str = "env";
const webEnvSchemeSecure: &str = "env+tls";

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

/// IsSet returns if the given env key is set.
/// remember ENV must be a non-empty. All empty
/// values are considered unset.
pub fn IsSet(key: &str) -> bool {
    Get(key, "") != ""
}

/// Get returns the value of the environment variable named by key.
/// If the variable is unset or set to an empty string, defaultValue is
/// returned.
pub fn Get(key: &str, defaultValue: &str) -> String {
    if !envOff.load(Ordering::SeqCst) {
        if let Ok((v, _, _)) = LookupEnv(key) {
            if !v.is_empty() {
                return goTrimSpace(&v).to_string();
            }
        }
    }
    goTrimSpace(defaultValue).to_string()
}

// strings.TrimSpace (unicode.IsSpace set).
fn goTrimSpace(s: &str) -> &str {
    s.trim_matches(|c: char| matches!(c, '\t' | '\n' | '\u{0b}' | '\u{0c}' | '\r' | ' ' | '\u{85}' | '\u{a0}') || (c as u32 > 0xff && c.is_whitespace()))
}

/// GetInt returns an integer if found in the environment
/// and returns the default value otherwise.
pub fn GetInt(key: &str, defaultValue: i64) -> Result<i64> {
    let v = Get(key, "");
    if v.is_empty() {
        return Ok(defaultValue);
    }
    goAtoi(&v)
}

/// GetDuration returns a parsed time.Duration if found in
/// the environment value, returns the default value duration
/// otherwise.
pub fn GetDuration(key: &str, defaultValue: Duration) -> Result<Duration> {
    let v = Get(key, "");
    if v.is_empty() {
        return Ok(defaultValue);
    }
    use s3lite_time::go_syntax::{parse_duration_go, LIMIT_STD};
    let ns = parse_duration_go(&v, LIMIT_STD, false, "time: ").map_err(|e| anyhow!("{}", e))?;
    if ns < 0 {
        return Err(anyhow!("time: negative duration {:?} is not representable", v));
    }
    Ok(Duration::new((ns / 1_000_000_000) as u64, (ns % 1_000_000_000) as u32))
}

/// List all envs with a given prefix. The names are reported under their primary spelling (once, however many spellings are
/// set) and the prefix may be given in any spelling; `Get` then finds the value under whichever spelling carries it.
pub fn List(prefix: &str) -> Vec<String> {
    let prefix = envname::canonical(prefix);
    let mut envs: Vec<String> = Vec::new();
    for (k, v) in Environ_pairs() {
        let name = envname::canonical(&k).into_owned();
        // env entries are "key=value"; strings.SplitN(env, "=", 2) must give two parts.
        if format!("{}={}", name, v).starts_with(prefix.as_ref()) && !envs.contains(&name) {
            envs.push(name);
        }
    }
    envs
}

// os.Environ as (key, value) pairs.
fn Environ_pairs() -> Vec<(String, String)> {
    std::env::vars_os().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect()
}

/// Environ returns a copy of strings representing the environment, in the form "key=value".
pub fn Environ() -> Vec<String> {
    Environ_pairs().into_iter().map(|(k, v)| format!("{}={}", k, v)).collect()
}

/// RegisterGlobalCAs register the global root CAs (DER certificates) used by `env+tls://` lookups.
pub fn RegisterGlobalCAs(CAs: &[Vec<u8>]) {
    *globalRootCAs.write() = Some(CAs.to_vec());
}

fn fetchHTTPConstituentParts(u: &url::Url) -> (String, String, String) {
    let mut envURL = u.to_string();
    let mut username = String::new();
    let mut password = String::new();
    static hostKeys: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new("^(https?://)(.*?):(.*?)@(.*?)$").unwrap());
    if let Some(parts) = hostKeys.captures(&envURL) {
        username = parts[2].to_string();
        password = parts[3].to_string();
        envURL = format!("{}{}", &parts[1], &parts[4]);
    }
    if username.is_empty() && password.is_empty() && !u.username().is_empty() {
        username = u.username().to_string();
        password = u.password().unwrap_or("").to_string();
    }
    (username, password, envURL)
}

fn b64url(b: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

// HS512 compact JWT with the same header and claims as jwx (alg, kid, typ + iss, sub, exp).
fn signEnvToken(username: &str, envKey: &str, password: &str) -> String {
    use hmac::{Hmac, Mac};
    let exp = (std::time::SystemTime::now() + Duration::from_secs(15 * 60)).duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
    let header = serde_json::json!({"alg": "HS512", "kid": "minio", "typ": "JWT"});
    let claims = serde_json::json!({"iss": username, "sub": envKey, "exp": exp});
    let signing = format!("{}.{}", b64url(header.to_string().as_bytes()), b64url(claims.to_string().as_bytes()));
    let mut mac = Hmac::<sha2::Sha512>::new_from_slice(password.as_bytes()).expect("HMAC accepts keys of any length");
    mac.update(signing.as_bytes());
    format!("{}.{}", signing, b64url(&mac.finalize().into_bytes()))
}

// fetchRemote GETs `reqURL` with the bearer token and returns the response body.
async fn fetchRemote(reqURL: String, token: String, cas: Option<Vec<Vec<u8>>>) -> Result<String> {
    // Adding a timeout of 6.5 seconds to deal with k3s slow dns resolution caused in turn by
    // CoreDNS 6 second default timeout.
    let mut b = reqwest::Client::builder().timeout(Duration::from_millis(6500)).connect_timeout(Duration::from_secs(3)).tcp_keepalive(Duration::from_secs(5));
    for der in cas.unwrap_or_default() {
        if let Ok(c) = reqwest::Certificate::from_der(&der) {
            b = b.add_root_certificate(c);
        }
    }
    let client = b.build().expect("an HTTP client with the bundled TLS backend");
    let resp = client.get(&reqURL).header("Authorization", format!("Bearer {}", token)).send().await?;
    Ok(String::from_utf8_lossy(&resp.bytes().await?).into_owned())
}

// joinLookup turns a panic of the lookup thread into an error.
fn joinLookup(r: std::thread::Result<Result<String>>) -> Result<String> {
    r.unwrap_or_else(|_| Err(anyhow!("remote environment lookup panicked")))
}

/// getEnvValueFromHTTP fetches the value of envKey from the `env://[user:pass@]host/path` (http) or
/// `env+tls://...` (https) server. Returns (value, username, password).
pub fn getEnvValueFromHTTP(urlStr: &str, envKey: &str) -> Result<(String, String, String)> {
    let httpURL = if let Some(rest) = urlStr.strip_prefix(&format!("{}://", webEnvScheme)) {
        format!("http://{}", rest)
    } else if let Some(rest) = urlStr.strip_prefix(&format!("{}://", webEnvSchemeSecure)) {
        format!("https://{}", rest)
    } else {
        // url.Parse accepts other schemes, but the scheme switch rejects them.
        url::Url::parse(urlStr).map_err(|e| anyhow!("parse {:?}: {}", urlStr, e))?;
        return Err(anyhow!("invalid arguments"));
    };
    let u = url::Url::parse(&httpURL).map_err(|e| anyhow!("parse {:?}: {}", urlStr, e))?;
    let (username, password, envURL) = fetchHTTPConstituentParts(&u);
    let token = signEnvToken(&username, envKey, &password);
    let reqURL = format!("{}?key={}", envURL, envKey);
    let cas = globalRootCAs.read().clone();
    // The reqwest client is async; run it on a private runtime thread so LookupEnv stays callable from sync and async code.
    let handle = std::thread::spawn(move || -> Result<String> {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(anyhow::Error::from);
        rt.and_then(|rt| rt.block_on(fetchRemote(reqURL, token, cas)))
    });
    let v = joinLookup(handle.join())?;
    Ok((v, username, password))
}

/// LookupEnv retrieves the value of the environment variable named by `key`.
///
/// If the value of the variable starts with "env://" or "env+tls://" it is
/// fetched from the referenced remote server. The fetched value is cached in a
/// separate environment variable prefixed with an underscore for subsequent
/// lookups should the remote server be unreachable. When fetching from a remote
/// server the username and password used are also returned.
///
/// For regular environment variables the value is returned as-is with empty
/// credentials. An unset variable gives an empty value.
pub fn LookupEnv(key: &str) -> Result<(String, String, String)> {
    // `key` is quoted to the remote server and cached under the spelling that carries the value.
    let (key, v) = match envname::resolve(key) {
        None => return Ok((String::new(), String::new(), String::new())),
        Some((name, v)) => (name, v.to_string_lossy().into_owned()),
    };
    if v.starts_with(&format!("{}://", webEnvScheme)) || v.starts_with(&format!("{}://", webEnvSchemeSecure)) {
        // If env value starts with `env*://` continue to parse and fetch from remote
        return match getEnvValueFromHTTP(goTrimSpace(&v), &key) {
            Err(err) => match std::env::var_os(format!("_{}", key)) {
                // fallback to cached value if-any.
                Some(cached) => Ok((cached.to_string_lossy().into_owned(), String::new(), String::new())),
                None => Err(err),
            },
            Ok((val, user, pwd)) => {
                // Set the ENV value to _env value, this value is a fallback in-case of
                // server restarts when webhook server is down.
                // FIXME: Audit that the environment access only happens in single-threaded code.
                unsafe { std::env::set_var(format!("_{}", key), &val) };
                Ok((val, user, pwd))
            }
        };
    }
    Ok((v, String::new(), String::new()))
}

// strconv.Atoi (base 10, int64): optional sign, digits only, "invalid syntax" / "value out of range" errors.
fn goAtoi(s: &str) -> Result<i64> {
    let fail = |why: &str| anyhow!("strconv.Atoi: parsing {:?}: {}", s, why);
    let (neg, digits) = match s.as_bytes().first() {
        Some(b'+') => (false, &s[1..]),
        Some(b'-') => (true, &s[1..]),
        _ => (false, s),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(fail("invalid syntax"));
    }
    let v: u128 = match digits.parse::<u128>() {
        Ok(v) => v,
        Err(_) => return Err(fail("value out of range")),
    };
    if neg {
        if v > (i64::MAX as u128) + 1 {
            return Err(fail("value out of range"));
        }
        Ok((v as i128).wrapping_neg() as i64)
    } else {
        if v > i64::MAX as u128 {
            return Err(fail("value out of range"));
        }
        Ok(v as i64)
    }
}
#[cfg(test)]
#[path = "env_tests.rs"]
mod tests;
