//! pkg shim `env` (owner: G5) -- pkg/env (env.go + web_env.go, v3.16.1)
//!
//! Environment lookup helpers, a port with one deliberate extension: the key is a variable of the `S3LITE_*` family and
//! every spelling of it is looked up (the primary one, then the legacy aliases, see `envname`; the first non-blank one
//! wins). Values returned by `Get` are whitespace trimmed, an empty value counts as unset
//! (`IsSet`), `LookupEnv` follows `env://` / `env+tls://` values to a remote server.
#![warn(unused_must_use)]
use hmac::KeyInit as _;
use crate::prelude::*;
use super::envname;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static ENV_OFF: AtomicBool = AtomicBool::new(false);
static SET_ENV_MUTEX: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
static GLOBAL_ROOT_C_AS: parking_lot::RwLock<Option<Vec<Vec<u8>>>> = parking_lot::RwLock::new(None);

const WEB_ENV_SCHEME: &str = "env";
const WEB_ENV_SCHEME_SECURE: &str = "env+tls";

/// SetEnvOn - turns on looking up environment for the Get/Lookup helpers.
pub fn set_env_on() {
    ENV_OFF.store(false, Ordering::SeqCst);
}

/// SetEnvOff - turns off looking up environment (values are not merged from env).
pub fn set_env_off() {
    ENV_OFF.store(true, Ordering::SeqCst);
}

/// LockSetEnv - serializes callers that toggle SetEnvOn/SetEnvOff. Drop the returned guard to unlock.
pub fn lock_set_env() -> parking_lot::MutexGuard<'static, ()> {
    SET_ENV_MUTEX.lock()
}

/// IsSet returns if the given env key is set.
/// remember ENV must be a non-empty. All empty
/// values are considered unset.
pub fn is_set(key: &str) -> bool {
    get_value(key, "") != ""
}

/// Get returns the value of the environment variable named by key.
/// If the variable is unset or set to an empty string, defaultValue is
/// returned.
pub fn get_value(key: &str, default_value: &str) -> String {
    if !ENV_OFF.load(Ordering::SeqCst)
        && let Ok((value, _, _)) = lookup_env(key)
            && !value.is_empty() {
                return go_trim_space(&value).to_string();
            }
    go_trim_space(default_value).to_string()
}

// strings.TrimSpace (unicode.IsSpace set).
fn go_trim_space(text: &str) -> &str {
    text.trim_matches(|character: char| matches!(character, '\t' | '\n' | '\u{0b}' | '\u{0c}' | '\r' | ' ' | '\u{85}' | '\u{a0}') || (character as u32 > 0xff && character.is_whitespace()))
}

/// GetInt returns an integer if found in the environment
/// and returns the default value otherwise.
pub fn get_int(key: &str, default_value: i64) -> Result<i64> {
    let value = get_value(key, "");
    if value.is_empty() {
        return Ok(default_value);
    }
    go_atoi(&value)
}

/// GetDuration returns a parsed time.Duration if found in
/// the environment value, returns the default value duration
/// otherwise.
pub fn get_duration(key: &str, default_value: Duration) -> Result<Duration> {
    let value = get_value(key, "");
    if value.is_empty() {
        return Ok(default_value);
    }
    use s3lite_time::go_syntax::{parse_duration_go, LIMIT_STD};
    let ns = parse_duration_go(&value, LIMIT_STD, false, "time: ").map_err(|error| anyhow!("{}", error))?;
    if ns < 0 {
        return Err(anyhow!("time: negative duration {:?} is not representable", value));
    }
    Ok(Duration::new((ns / 1_000_000_000) as u64, (ns % 1_000_000_000) as u32))
}

/// List all envs with a given prefix. The names are reported under their primary spelling (once, however many spellings are
/// set) and the prefix may be given in any spelling; `Get` then finds the value under whichever spelling carries it.
pub fn list_all(prefix: &str) -> Vec<String> {
    let prefix = envname::canonical(prefix);
    let mut envs: Vec<String> = Vec::new();
    for (k, value) in environ_pairs() {
        let name = envname::canonical(&k).into_owned();
        // env entries are "key=value"; strings.SplitN(env, "=", 2) must give two parts.
        if format!("{}={}", name, value).starts_with(prefix.as_ref()) && !envs.contains(&name) {
            envs.push(name);
        }
    }
    envs
}

// os.Environ as (key, value) pairs.
fn environ_pairs() -> Vec<(String, String)> {
    std::env::vars_os().map(|(k, value)| (k.to_string_lossy().into_owned(), value.to_string_lossy().into_owned())).collect()
}

/// Environ returns a copy of strings representing the environment, in the form "key=value".
pub fn environ() -> Vec<String> {
    environ_pairs().into_iter().map(|(k, value)| format!("{}={}", k, value)).collect()
}

/// RegisterGlobalCAs register the global root CAs (DER certificates) used by `env+tls://` lookups.
pub fn register_global_c_as(c_as: &[Vec<u8>]) {
    *GLOBAL_ROOT_C_AS.write() = Some(c_as.to_vec());
}

fn fetch_http_constituent_parts(url: &url::Url) -> (String, String, String) {
    let mut env_url = url.to_string();
    let mut username = String::new();
    let mut password = String::new();
    static HOST_KEYS: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new("^(https?://)(.*?):(.*?)@(.*?)$").unwrap());
    if let Some(parts) = HOST_KEYS.captures(&env_url) {
        username = parts[2].to_string();
        password = parts[3].to_string();
        env_url = format!("{}{}", &parts[1], &parts[4]);
    }
    if username.is_empty() && password.is_empty() && !url.username().is_empty() {
        username = url.username().to_string();
        password = url.password().unwrap_or("").to_string();
    }
    (username, password, env_url)
}

fn b64url(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

// HS512 compact JWT with the same header and claims as jwx (alg, kid, typ + iss, sub, exp).
fn sign_env_token(username: &str, env_key: &str, password: &str) -> String {
    use hmac::{Hmac, Mac};
    let exp = (std::time::SystemTime::now() + Duration::from_secs(15 * 60)).duration_since(std::time::UNIX_EPOCH).map(|duration| duration.as_secs()).unwrap_or_default();
    let header = serde_json::json!({"alg": "HS512", "kid": "minio", "typ": "JWT"});
    let claims = serde_json::json!({"iss": username, "sub": env_key, "exp": exp});
    let signing = format!("{}.{}", b64url(header.to_string().as_bytes()), b64url(claims.to_string().as_bytes()));
    let mut mac = Hmac::<sha2::Sha512>::new_from_slice(password.as_bytes()).expect("HMAC accepts keys of any length");
    mac.update(signing.as_bytes());
    format!("{}.{}", signing, b64url(&mac.finalize().into_bytes()))
}

// fetchRemote GETs `reqURL` with the bearer token and returns the response body.
async fn fetch_remote(req_url: String, token: String, cas: Option<Vec<Vec<u8>>>) -> Result<String> {
    // Adding a timeout of 6.5 seconds to deal with k3s slow dns resolution caused in turn by
    // CoreDNS 6 second default timeout.
    let mut builder = reqwest::Client::builder().timeout(Duration::from_millis(6500)).connect_timeout(Duration::from_secs(3)).tcp_keepalive(Duration::from_secs(5));
    for der in cas.unwrap_or_default() {
        if let Ok(certificate) = reqwest::Certificate::from_der(&der) {
            builder = builder.add_root_certificate(certificate);
        }
    }
    let client = builder.build().expect("an HTTP client with the bundled TLS backend");
    let response = client.get(&req_url).header("Authorization", format!("Bearer {}", token)).send().await?;
    Ok(String::from_utf8_lossy(&response.bytes().await?).into_owned())
}

// joinLookup turns a panic of the lookup thread into an error.
fn join_lookup(result: std::thread::Result<Result<String>>) -> Result<String> {
    result.unwrap_or_else(|_| Err(anyhow!("remote environment lookup panicked")))
}

/// getEnvValueFromHTTP fetches the value of envKey from the `env://[user:pass@]host/path` (http) or
/// `env+tls://...` (https) server. Returns (value, username, password).
pub fn get_env_value_from_http(url_str: &str, env_key: &str) -> Result<(String, String, String)> {
    let http_url = if let Some(rest) = url_str.strip_prefix(&format!("{}://", WEB_ENV_SCHEME)) {
        format!("http://{}", rest)
    } else if let Some(rest) = url_str.strip_prefix(&format!("{}://", WEB_ENV_SCHEME_SECURE)) {
        format!("https://{}", rest)
    } else {
        // url.Parse accepts other schemes, but the scheme switch rejects them.
        url::Url::parse(url_str).map_err(|error| anyhow!("parse {:?}: {}", url_str, error))?;
        return Err(anyhow!("invalid arguments"));
    };
    let url = url::Url::parse(&http_url).map_err(|error| anyhow!("parse {:?}: {}", url_str, error))?;
    let (username, password, env_url) = fetch_http_constituent_parts(&url);
    let token = sign_env_token(&username, env_key, &password);
    let req_url = format!("{}?key={}", env_url, env_key);
    let cas = GLOBAL_ROOT_C_AS.read().clone();
    // The reqwest client is async; run it on a private runtime thread so LookupEnv stays callable from sync and async code.
    let handle = std::thread::spawn(move || -> Result<String> {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(anyhow::Error::from);
        rt.and_then(|rt| rt.block_on(fetch_remote(req_url, token, cas)))
    });
    let value = join_lookup(handle.join())?;
    Ok((value, username, password))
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
pub fn lookup_env(key: &str) -> Result<(String, String, String)> {
    // `key` is quoted to the remote server and cached under the spelling that carries the value.
    let (key, resolved_value) = match envname::resolve(key) {
        None => return Ok((String::new(), String::new(), String::new())),
        Some((name, raw_value)) => (name, raw_value.to_string_lossy().into_owned()),
    };
    if resolved_value.starts_with(&format!("{}://", WEB_ENV_SCHEME)) || resolved_value.starts_with(&format!("{}://", WEB_ENV_SCHEME_SECURE)) {
        // If env value starts with `env*://` continue to parse and fetch from remote
        return match get_env_value_from_http(go_trim_space(&resolved_value), &key) {
            Err(error) => match std::env::var_os(format!("_{}", key)) {
                // fallback to cached value if-any.
                Some(cached) => Ok((cached.to_string_lossy().into_owned(), String::new(), String::new())),
                None => Err(error),
            },
            Ok((value, user, pwd)) => {
                // Set the ENV value to _env value, this value is a fallback in-case of
                // server restarts when webhook server is down.
                // FIXME: Audit that the environment access only happens in single-threaded code.
                unsafe { std::env::set_var(format!("_{}", key), &value) };
                Ok((value, user, pwd))
            }
        };
    }
    Ok((resolved_value, String::new(), String::new()))
}

// strconv.Atoi (base 10, int64): optional sign, digits only, "invalid syntax" / "value out of range" errors.
fn go_atoi(text: &str) -> Result<i64> {
    let fail = |why: &str| anyhow!("strconv.Atoi: parsing {:?}: {}", text, why);
    let (neg, digits) = match text.as_bytes().first() {
        Some(b'+') => (false, &text[1..]),
        Some(b'-') => (true, &text[1..]),
        _ => (false, text),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(fail("invalid syntax"));
    }
    let value: u128 = match digits.parse::<u128>() {
        Ok(value) => value,
        Err(_) => return Err(fail("value out of range")),
    };
    if neg {
        if value > (i64::MAX as u128) + 1 {
            return Err(fail("value out of range"));
        }
        Ok((value as i128).wrapping_neg() as i64)
    } else {
        if value > i64::MAX as u128 {
            return Err(fail("value out of range"));
        }
        Ok(value as i64)
    }
}
#[cfg(test)]
#[path = "env_tests.rs"]
mod tests;
