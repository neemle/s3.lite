//! pkg shim `env` (owner: G5) -- pkg/env
//!
//! Environment lookup helpers, a port with one deliberate extension: the key is a variable of the `S3LITE_*` family and
//! every spelling of it is looked up (the primary one, then the legacy aliases, see `envname`; the first non-blank one
//! wins). `Get` trims the value and `IsSet` checks whether the result is nonempty.
//! `LookupEnv` follows `env://` / `env+tls://` values to a remote server.
#![warn(unused_must_use)]
use hmac::KeyInit as _;
use anyhow::anyhow;
use crate::prelude::Result;
use super::envname;
use crate::domain::kernel::vendor;
use crate::domain::kernel::vendor_ident::Ident;
use std::ffi::{OsStr, OsString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static ENV_OFF: AtomicBool = AtomicBool::new(false);
static SET_ENV_MUTEX: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
static GLOBAL_ROOT_C_AS: parking_lot::RwLock<Option<Vec<Vec<u8>>>> = parking_lot::RwLock::new(None);

const WEB_ENV_SCHEME: &str = "env";
const WEB_ENV_SCHEME_SECURE: &str = "env+tls";

/// The key id in the header of the token of a remote environment server: the vendor name.
pub(crate) static JWT_KEY_ID: Ident = Ident::name("");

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
/// An unset or empty value uses the default. A whitespace-only value trims to an empty string.
pub fn get_value(key: &str, default_value: &str) -> String {
    if !ENV_OFF.load(Ordering::SeqCst)
        && let Ok((value, _, _)) = lookup_env(key)
        && !value.is_empty()
    {
        return wire_trim_space(&value).to_owned();
    }
    wire_trim_space(default_value).to_owned()
}

// strings.TrimSpace (unicode.IsSpace set).
fn wire_trim_space(text: &str) -> &str {
    text.trim_matches(|character: char| matches!(character, '\t' | '\n' | '\u{0b}' | '\u{0c}' | '\r' | ' ' | '\u{85}' | '\u{a0}') || (character as u32 > 0xff && character.is_whitespace()))
}

/// [`get_value`] (without a default) for what is read to find the vendor name: `VENDOR_COMPAT` itself and the name of the config
/// environment file. It never uses the process-global vendor profile, so the profile can still be installed afterwards; the
/// spellings looked up are the ones of the default profile.
pub fn get_value_before_vendor(key: &str) -> String {
    let mut write_cached = envname::WRITE_PROCESS_VALUE;
    let found = follow_remote(envname::resolve_before_vendor(key), &get_env_value_from_http, &|name| std::env::var_os(name), &mut write_cached);
    match found {
        Ok((value, _, _)) if !ENV_OFF.load(Ordering::SeqCst) => wire_trim_space(&value).to_owned(),
        _ => String::new(),
    }
}

/// GetInt returns an integer if found in the environment
/// and returns the default value otherwise.
pub fn get_int(key: &str, default_value: i64) -> Result<i64> {
    let value = get_value(key, "");
    if value.is_empty() {
        return Ok(default_value);
    }
    wire_atoi(&value)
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
    envname::all_vars_os().into_iter().map(|(k, value)| (k.to_string_lossy().into_owned(), value.to_string_lossy().into_owned())).collect()
}

/// RegisterGlobalCAs register the global root CAs (DER certificates) used by `env+tls://` lookups.
pub fn register_global_c_as(c_as: &[Vec<u8>]) {
    *GLOBAL_ROOT_C_AS.write() = Some(c_as.to_vec());
}

fn fetch_http_constituent_parts(url: &url::Url) -> (String, String, String) {
    let username = url.username().to_string();
    let password = url.password().unwrap_or_default().to_string();
    let mut endpoint = url.clone();
    // The caller supplies an HTTP(S) URL. Its userinfo is used to sign the token.
    let _ = endpoint.set_password(None);
    let _ = endpoint.set_username("");
    (username, password, endpoint.to_string())
}

fn b64url(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

// HS512 compact JWT with the same header and claims as jwx (alg, kid, typ + iss, sub, exp).
fn sign_env_token(username: &str, env_key: &str, password: &str) -> String {
    use hmac::{Hmac, Mac};
    let exp = (std::time::SystemTime::now() + Duration::from_secs(15 * 60)).duration_since(std::time::UNIX_EPOCH).map(|duration| duration.as_secs()).unwrap_or_default();
    // The lookup that finds the vendor name signs a token too: with the default name, without settling it.
    let key_id = JWT_KEY_ID.build(&vendor::installed().cloned().unwrap_or_default());
    let header = serde_json::json!({"alg": "HS512", "kid": key_id, "typ": "JWT"});
    let claims = serde_json::json!({"iss": username, "sub": env_key, "exp": exp});
    let signing = format!("{}.{}", b64url(header.to_string().as_bytes()), b64url(claims.to_string().as_bytes()));
    let mut mac = Hmac::<sha2::Sha512>::new_from_slice(password.as_bytes()).expect("HMAC accepts keys of any length");
    mac.update(signing.as_bytes());
    format!("{}.{}", signing, b64url(&mac.finalize().into_bytes()))
}

// fetchRemote GETs `reqURL` with the bearer token and returns the response body.
async fn fetch_remote(req_url: String, token: String, cas: Option<Vec<Vec<u8>>>) -> Result<String> {
    let request = build_remote_request(&req_url, &token, cas)?;
    read_remote_value(request.send()).await
}

fn build_remote_request(req_url: &str, token: &str, cas: Option<Vec<Vec<u8>>>) -> reqwest::Result<reqwest::RequestBuilder> {
    // Adding a timeout of 6.5 seconds to deal with k3s slow dns resolution caused in turn by
    // CoreDNS 6 second default timeout.
    let mut builder = reqwest::Client::builder().timeout(Duration::from_millis(6500)).connect_timeout(Duration::from_secs(3)).tcp_keepalive(Duration::from_secs(5));
    builder = cas.unwrap_or_default().iter().flat_map(|der| reqwest::Certificate::from_der(der)).fold(builder, |builder, certificate| builder.add_root_certificate(certificate));
    let client = builder.build()?;
    Ok(client.get(req_url).header("Authorization", format!("Bearer {}", token)))
}

async fn read_remote_value(reply: impl std::future::Future<Output = reqwest::Result<reqwest::Response>>) -> Result<String> {
    // Webhook query parameters can contain credentials. Reqwest attaches the URL to both errors.
    let response = reply.await.map_err(reqwest::Error::without_url)?;
    let status = response.status();
    if !status.is_success() {
        return Err(anyhow!("environment endpoint returned HTTP {status}"));
    }
    let body = response.bytes().await.map_err(reqwest::Error::without_url)?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

// joinLookup turns a panic of the lookup thread into an error.
fn join_lookup(result: std::thread::Result<Result<String>>) -> Result<String> {
    result.unwrap_or_else(|_| Err(anyhow!("remote environment lookup panicked")))
}

/// getEnvValueFromHTTP fetches the value of envKey from the `env://[user:pass@]host/path` (http) or
/// `env+tls://...` (https) server. Returns (value, username, password).
pub fn get_env_value_from_http(url_str: &str, env_key: &str) -> Result<(String, String, String)> {
    get_env_value_with(url_str, env_key, &run_remote_lookup)
}

fn split_webhook_url(value: &str) -> Option<(&'static str, &str)> {
    let (scheme, address) = value.split_once("://")?;
    if scheme.eq_ignore_ascii_case(WEB_ENV_SCHEME) {
        Some(("http", address))
    } else if scheme.eq_ignore_ascii_case(WEB_ENV_SCHEME_SECURE) {
        Some(("https", address))
    } else {
        None
    }
}

fn get_env_value_with(
    url_str: &str,
    env_key: &str,
    fetch: &dyn Fn(String, String, Option<Vec<Vec<u8>>>) -> Result<String>,
) -> Result<(String, String, String)> {
    let parse_error = |error| anyhow!("parse environment endpoint: {error}");
    let Some((scheme, address)) = split_webhook_url(url_str) else {
        // url.Parse accepts other schemes, but the scheme switch rejects them.
        url::Url::parse(url_str).map_err(parse_error)?;
        return Err(anyhow!("invalid arguments"));
    };
    let mut url = url::Url::parse(&format!("{scheme}://{address}")).map_err(parse_error)?;
    if let Some(query) = url.query() {
        // The lookup key is reserved. Keep the encoding and order of the endpoint's other parameters.
        let retained_query = query
            .split('&')
            .filter(|field| url::form_urlencoded::parse(field.as_bytes()).all(|(name, _)| name != "key"))
            .collect::<Vec<_>>()
            .join("&");
        url.set_query(Some(&retained_query));
    }
    url.query_pairs_mut().append_pair("key", env_key);
    url.set_fragment(None);
    let (username, password, req_url) = fetch_http_constituent_parts(&url);
    let decode_credential = |encoded: &str| {
        s3lite_urlkit::path_unescape(encoded).map_err(|_| anyhow!("invalid escape in environment endpoint credentials"))
    };
    let username = decode_credential(&username)?;
    let password = decode_credential(&password)?;
    let token = sign_env_token(&username, env_key, &password);
    let cas = GLOBAL_ROOT_C_AS.read().clone();
    let value = fetch(req_url, token, cas)?;
    Ok((value, username, password))
}

fn run_remote_lookup(req_url: String, token: String, cas: Option<Vec<Vec<u8>>>) -> Result<String> {
    // The reqwest client is async; run it on a private runtime thread so LookupEnv stays callable from sync and async code.
    let handle = std::thread::spawn(move || -> Result<String> {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(anyhow::Error::from);
        rt.and_then(|rt| rt.block_on(fetch_remote(req_url, token, cas)))
    });
    join_lookup(handle.join())
}

/// LookupEnv retrieves the value of the environment variable named by `key`.
///
/// If the trimmed value starts with "env://" or "env+tls://" it is
/// fetched from the referenced remote server. The fetched value is cached in a
/// separate environment variable prefixed with an underscore for subsequent
/// lookups should the remote server be unreachable. When fetching from a remote
/// server the username and password used are also returned.
///
/// For regular environment variables the value is returned as-is with empty
/// credentials. An unset variable gives an empty value.
pub fn lookup_env(key: &str) -> Result<(String, String, String)> {
    let mut write_cached = envname::WRITE_PROCESS_VALUE;
    lookup_env_with(
        key,
        &get_env_value_from_http,
        &|name| std::env::var_os(name),
        &mut write_cached,
    )
}

fn lookup_env_with(
    key: &str,
    fetch: &dyn Fn(&str, &str) -> Result<(String, String, String)>,
    read_cached: &dyn Fn(&str) -> Option<OsString>,
    write_cached: &mut dyn FnMut(&str, &OsStr),
) -> Result<(String, String, String)> {
    follow_remote(envname::resolve(key), fetch, read_cached, write_cached)
}

/// The value of the spelling `resolved` found, fetched from the remote server it names when it names one.
fn follow_remote(
    resolved: Option<(String, OsString)>,
    fetch: &dyn Fn(&str, &str) -> Result<(String, String, String)>,
    read_cached: &dyn Fn(&str) -> Option<OsString>,
    write_cached: &mut dyn FnMut(&str, &OsStr),
) -> Result<(String, String, String)> {
    // The key is quoted to the remote server and cached under the spelling that carries the value.
    let (key, resolved_value) = match resolved {
        None => return Ok((String::new(), String::new(), String::new())),
        Some((name, raw_value)) => (name, raw_value.to_string_lossy().into_owned()),
    };
    let trimmed_value = wire_trim_space(&resolved_value);
    if split_webhook_url(trimmed_value).is_some() {
        // If env value starts with `env*://` continue to parse and fetch from remote
        let cache_key = format!("_{key}");
        let result = match fetch(trimmed_value, &key) {
            Ok((value, _, _)) if value.contains('\0') => Err(anyhow!("environment value contains a NUL byte")),
            other => other,
        };
        return match result {
            Err(error) => match read_cached(&cache_key) {
                // fallback to cached value if-any.
                Some(cached) => Ok((cached.to_string_lossy().into_owned(), String::new(), String::new())),
                None => Err(error),
            },
            Ok((value, user, pwd)) => {
                // Set the ENV value to _env value, this value is a fallback in-case of
                // server restarts when webhook server is down.
                write_cached(&cache_key, value.as_ref());
                Ok((value, user, pwd))
            }
        };
    }
    Ok((resolved_value, String::new(), String::new()))
}

// strconv.Atoi (base 10, int64): optional sign, digits only, "invalid syntax" / "value out of range" errors.
fn wire_atoi(text: &str) -> Result<i64> {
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
#[cfg(test)]
#[path = "env_url_tests.rs"]
mod url_tests;
#[cfg(test)]
#[path = "env_status_regression_tests.rs"]
mod status_regression_tests;
#[cfg(test)]
#[path = "env_nul_regression_tests.rs"]
mod nul_regression_tests;
#[cfg(test)]
#[path = "env_blank_regression_tests.rs"]
mod blank_regression_tests;
