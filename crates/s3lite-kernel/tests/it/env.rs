//! pkg::env: every test takes `LockSetEnv()` (the global on/off switch and the process environment are shared)
//! and uses its own variable names.
use s3lite_kernel::pkg::env::{
    get_env_value_from_http, get_int, get_value, is_set, list_all, lock_set_env, lookup_env,
    register_global_c_as, set_env_off, set_env_on,
};
use base64::Engine as _;
use hmac::KeyInit as _;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

fn guard() -> parking_lot::MutexGuard<'static, ()> {
    let test_lock_set_env = lock_set_env();
    set_env_on();
    test_lock_set_env
}

fn set(key: &str, text: &str) {
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var(key, text) };
}

#[test]
fn get_returns_trimmed_values_or_the_default() {
    let _g = guard();
    set("S3L_ENV_GET_A", "  value \t\n");
    assert_eq!(get_value("S3L_ENV_GET_A", "dflt"), "value");
    assert_eq!(get_value("S3L_ENV_GET_UNSET", "  dflt "), "dflt");
    set("S3L_ENV_GET_EMPTY", "");
    assert_eq!(get_value("S3L_ENV_GET_EMPTY", "d2"), "d2", "an empty value counts as unset");
    set("S3L_ENV_GET_BLANK", " \u{a0}\u{2003} ");
    assert_eq!(get_value("S3L_ENV_GET_BLANK", ""), "", "unicode spaces are trimmed like strings.TrimSpace");
    set("S3L_ENV_GET_NEL", "\u{85}x\u{0b}\u{0c}");
    assert_eq!(get_value("S3L_ENV_GET_NEL", ""), "x");
}

#[test]
fn is_set_means_non_empty() {
    let _g = guard();
    set("S3L_ENV_ISSET", "x");
    assert!(is_set("S3L_ENV_ISSET"));
    set("S3L_ENV_ISSET_EMPTY", "");
    assert!(!is_set("S3L_ENV_ISSET_EMPTY"));
    assert!(!is_set("S3L_ENV_ISSET_MISSING"));
}

#[test]
fn set_env_off_ignores_the_process_environment() {
    let _g = guard();
    set("S3L_ENV_OFF", "from-env");
    assert_eq!(get_value("S3L_ENV_OFF", "dflt"), "from-env");
    set_env_off();
    assert_eq!(get_value("S3L_ENV_OFF", "dflt"), "dflt");
    assert!(!is_set("S3L_ENV_OFF"));
    set_env_on();
    assert_eq!(get_value("S3L_ENV_OFF", "dflt"), "from-env");
}

#[test]
fn get_int_parses_like_atoi() {
    let _g = guard();
    assert_eq!(get_int("S3L_ENV_INT_UNSET", 7).unwrap(), 7);
    for (value, want) in [("42", 42), ("-42", -42), ("+5", 5), ("0", 0), ("9223372036854775807", i64::MAX), ("-9223372036854775808", i64::MIN)] {
        set("S3L_ENV_INT", value);
        assert_eq!(get_int("S3L_ENV_INT", 1).unwrap(), want, "{value}");
    }
    for value in ["x", "1.5", "+", "-", "12a", "0x10", "1 2"] {
        set("S3L_ENV_INT", value);
        let error = get_int("S3L_ENV_INT", 1).unwrap_err().to_string();
        assert_eq!(error, format!("strconv.Atoi: parsing {:?}: invalid syntax", value.trim()), "{value}");
    }
    for value in ["9223372036854775808", "-9223372036854775809", "99999999999999999999999999999999999999999999"] {
        set("S3L_ENV_INT", value);
        let error = get_int("S3L_ENV_INT", 1).unwrap_err().to_string();
        assert!(error.ends_with(": value out of range"), "{value}: {error}");
    }
}

#[test]
fn list_and_environ() {
    let _g = guard();
    set("S3L_ENV_LIST_ONE", "1");
    set("S3L_ENV_LIST_TWO", "2");
    let mut keys = list_all("S3L_ENV_LIST_");
    keys.sort();
    assert_eq!(keys, vec!["S3L_ENV_LIST_ONE", "S3L_ENV_LIST_TWO"]);
    assert!(list_all("S3L_ENV_NO_SUCH_PREFIX_").is_empty());
}

// ---- remote values (env://) ----

/// One-shot HTTP server; returns the port and a handle that yields the raw request text.
fn serve(status: &'static str, body: &'static str) -> (u16, std::thread::JoinHandle<String>) {
    let tcp_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = tcp_listener.local_addr().unwrap().port();
    let test_thread = std::thread::spawn(move || {
        let (mut text, _) = tcp_listener.accept().unwrap();
        text.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut request = Vec::new();
        let mut items = [0u8; 1024];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = text.read(&mut items).unwrap();
            if n == 0 {
                break;
            }
            request.extend_from_slice(&items[..n]);
        }
        write!(text, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        String::from_utf8_lossy(&request).into_owned()
    });
    (port, test_thread)
}

fn closed_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

#[test]
fn lookup_env_plain_values_have_no_credentials() {
    let _g = guard();
    assert_eq!(lookup_env("S3L_ENV_LOOKUP_UNSET").unwrap(), (String::new(), String::new(), String::new()));
    set("S3L_ENV_LOOKUP", "plain value");
    assert_eq!(lookup_env("S3L_ENV_LOOKUP").unwrap(), ("plain value".to_string(), String::new(), String::new()));
}

#[test]
fn lookup_env_fetches_remote_values_with_a_signed_bearer_token_and_caches_them() {
    let _g = guard();
    let (port, request) = serve("200 OK", "remote-secret");
    set("S3L_ENV_REMOTE", &format!("env://alice:s3cr3t@127.0.0.1:{port}/vars"));
    let (value, user, pass) = lookup_env("S3L_ENV_REMOTE").unwrap();
    assert_eq!((value.as_str(), user.as_str(), pass.as_str()), ("remote-secret", "alice", "s3cr3t"));
    let request = request.join().unwrap();
    assert!(request.starts_with("GET /vars?key=S3L_ENV_REMOTE HTTP/1.1"), "{request}");
    let auth = request.lines().find(|item| item.to_ascii_lowercase().starts_with("authorization:")).expect("authorization header");
    let token = auth.split("Bearer ").nth(1).unwrap().trim();
    let parts: Vec<&str> = token.split('.').collect();
    assert_eq!(parts.len(), 3, "compact JWT");
    use base64::Engine;
    let dec = |text: &str| String::from_utf8(base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(text).unwrap()).unwrap();
    assert_eq!(dec(parts[0]), r#"{"alg":"HS512","kid":"minio","typ":"JWT"}"#);
    let claims: serde_json::Value = serde_json::from_str(&dec(parts[1])).unwrap();
    assert_eq!(claims["iss"], "alice");
    assert_eq!(claims["sub"], "S3L_ENV_REMOTE");
    assert!(claims["exp"].as_u64().unwrap() > 0);
    // the value is cached for restarts while the server is down
    assert_eq!(std::env::var("_S3L_ENV_REMOTE").unwrap(), "remote-secret");
    // Get() goes through the same lookup
    let (port2, h2) = serve("200 OK", "  second ");
    set("S3L_ENV_REMOTE_GET", &format!("env://u:p@127.0.0.1:{port2}/x"));
    assert_eq!(get_value("S3L_ENV_REMOTE_GET", ""), "second");
    h2.join().unwrap();
}

#[test]
fn lookup_env_falls_back_to_the_cached_value_when_the_server_is_down() {
    let _g = guard();
    let port = closed_port();
    set("S3L_ENV_DOWN", &format!("env://u:p@127.0.0.1:{port}/x"));
    assert!(lookup_env("S3L_ENV_DOWN").is_err(), "no cache yet: the fetch error surfaces");
    assert_eq!(get_value("S3L_ENV_DOWN", "dflt"), "dflt", "Get swallows the error");
    set("_S3L_ENV_DOWN", "cached-value");
    assert_eq!(lookup_env("S3L_ENV_DOWN").unwrap(), ("cached-value".to_string(), String::new(), String::new()));
}

#[test]
fn remote_lookup_supports_the_tls_scheme_and_global_cas() {
    let _g = guard();
    // an invalid DER is ignored, a valid one is added; the connection then fails (nothing speaks TLS there)
    let pem = include_str!("../../../../tests/fixtures/go_tls/ca1.pem");
    use base64::Engine;
    let body: String = pem.lines().filter(|item| !item.starts_with("-----")).collect();
    let der = base64::engine::general_purpose::STANDARD.decode(body.trim()).unwrap();
    register_global_c_as(&[b"not a certificate".to_vec(), der]);
    let port = closed_port();
    let error = get_env_value_from_http(&format!("env+tls://u:p@127.0.0.1:{port}/x"), "K").unwrap_err();
    assert!(!error.to_string().is_empty());
    // lookup_env takes the tls scheme as a remote value too; without a cached value the fetch error surfaces
    set("S3L_ENV_TLS", &format!("env+tls://u:p@127.0.0.1:{port}/x"));
    assert!(lookup_env("S3L_ENV_TLS").is_err());
    register_global_c_as(&[]);
}

#[test]
fn remote_lookup_without_userinfo_and_with_an_http_error_body() {
    let _g = guard();
    let (port, join_handle) = serve("500 Internal Server Error", "boom");
    let (value, user, pass) = get_env_value_from_http(&format!("env://127.0.0.1:{port}/p"), "K").unwrap();
    assert_eq!((value.as_str(), user.as_str(), pass.as_str()), ("boom", "", ""), "the body is returned whatever the status");
    join_handle.join().unwrap();
    // userinfo with an empty password is read through the URL parser
    let (port, join_handle) = serve("200 OK", "v");
    let (_, user, pass) = get_env_value_from_http(&format!("env://bob@127.0.0.1:{port}/p"), "K").unwrap();
    assert_eq!((user.as_str(), pass.as_str()), ("bob", ""));
    join_handle.join().unwrap();
}

#[test]
fn remote_lookup_rejects_bad_urls() {
    let _g = guard();
    assert_eq!(get_env_value_from_http("ftp://host/x", "K").unwrap_err().to_string(), "invalid arguments");
    assert!(get_env_value_from_http("::not a url::", "K").unwrap_err().to_string().starts_with("parse "));
    assert!(get_env_value_from_http("env://[bad", "K").unwrap_err().to_string().starts_with("parse "));
}

#[test]
fn a_response_cut_short_is_an_error_not_a_partial_value() {
    let _g = guard();
    let tcp_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = tcp_listener.local_addr().unwrap().port();
    let test_thread = std::thread::spawn(move || {
        let (mut text, _) = tcp_listener.accept().unwrap();
        let mut items = [0u8; 1024];
        let _ = text.read(&mut items);
        // promises 100 bytes, delivers 5, then hangs up
        write!(text, "HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nhello").unwrap();
    });
    let error = get_env_value_from_http(&format!("env://u:p@127.0.0.1:{port}/x"), "K").unwrap_err();
    assert!(!error.to_string().is_empty());
    test_thread.join().unwrap();
}
