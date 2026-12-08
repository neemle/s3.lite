use super::*;

#[test]
fn a_successful_remote_lookup_caches_the_resolving_spelling_for_an_outage() {
    const PRIMARY: &str = "S3LITE_NOTIFY_WEBHOOK_AUTH_TOKEN_coverage_cache";
    const LEGACY: &str = "SILO_NOTIFY_WEBHOOK_AUTH_TOKEN_coverage_cache";
    const CACHE: &str = "_SILO_NOTIFY_WEBHOOK_AUTH_TOKEN_coverage_cache";
    const URL: &str = "env+tls://operator:example@config.example/variables";
    struct DropOverrides;
    impl Drop for DropOverrides {
        fn drop(&mut self) {
            envname::drop_override(PRIMARY);
            envname::drop_override(LEGACY);
        }
    }

    let _overrides = DropOverrides;
    envname::override_var(PRIMARY, None);
    envname::override_var(LEGACY, Some(URL));
    let mut cache = std::collections::HashMap::new();
    let fetched = lookup_env_with(
        PRIMARY,
        &|url, key| {
            assert_eq!((url, key), (URL, LEGACY));
            Ok(("saved-value".into(), "operator".into(), "example".into()))
        },
        &|_| panic!("a successful reply does not read the cache"),
        &mut |key, value| {
            cache.insert(key.to_owned(), std::ffi::OsString::from(value));
        },
    )
    .unwrap();
    assert_eq!(fetched, ("saved-value".into(), "operator".into(), "example".into()));
    assert_eq!(cache[CACHE], "saved-value");

    let fallback = lookup_env_with(
        PRIMARY,
        &|_, _| Err(anyhow!("configuration webhook unavailable")),
        &|key| cache.get(key).cloned(),
        &mut |_, _| panic!("a failed fetch does not overwrite the cache"),
    )
    .unwrap();
    assert_eq!(fallback, ("saved-value".into(), String::new(), String::new()));
}

#[test]
fn configured_numbers_trim_spaces_and_distinguish_missing_invalid_and_overflowing_values() {
    const KEY: &str = "S3LITE_KERNEL_TEST_INT_LIMIT";
    struct RestoreEnv(bool);
    impl Drop for RestoreEnv {
        fn drop(&mut self) {
            if self.0 {
                set_env_off();
            } else {
                set_env_on();
            }
            envname::drop_override(KEY);
        }
    }

    let _lock = lock_set_env();
    let _restore = RestoreEnv(ENV_OFF.load(Ordering::SeqCst));
    set_env_on();
    envname::override_var(KEY, None);
    assert!(!is_set(KEY));
    assert_eq!(get_int(KEY, 42).unwrap(), 42);

    envname::override_var(KEY, Some("\u{2003}+7\t"));
    assert_eq!(lookup_env(KEY).unwrap().0, "\u{2003}+7\t");
    assert!(is_set(KEY));
    assert_eq!(get_int(KEY, 42).unwrap(), 7);
    set_env_off();
    assert_eq!(get_value(KEY, "\u{a0}default\r"), "default");
    set_env_on();

    envname::override_var(KEY, Some("-9223372036854775808"));
    assert_eq!(get_int(KEY, 42).unwrap(), i64::MIN);
    for (value, reason) in [
        ("-", "invalid syntax"),
        ("6ms", "invalid syntax"),
        ("9223372036854775808", "value out of range"),
        ("-9223372036854775809", "value out of range"),
        ("9999999999999999999999999999999999999999", "value out of range"),
    ] {
        envname::override_var(KEY, Some(value));
        assert_eq!(get_int(KEY, 42).unwrap_err().to_string(), format!("strconv.Atoi: parsing {value:?}: {reason}"));
    }
}

#[test]
fn listing_configuration_reports_each_aliased_name_once() {
    const PRIMARY: &str = "S3LITE_KERNEL_TEST_ENDPOINTS_PRIMARY";
    const ALIAS: &str = "SILO_KERNEL_TEST_ENDPOINTS_PRIMARY";
    struct DropOverrides;
    impl Drop for DropOverrides {
        fn drop(&mut self) {
            envname::drop_override(PRIMARY);
            envname::drop_override(ALIAS);
        }
    }
    let _overrides = DropOverrides;
    envname::override_var(PRIMARY, Some("east"));
    envname::override_var(ALIAS, Some("west"));
    assert_eq!(list_all("SILO_KERNEL_TEST_ENDPOINTS_PRIMARY"), [PRIMARY]);
}

#[test]
fn a_malformed_remote_value_falls_back_to_the_declared_default() {
    const KEY: &str = "S3LITE_KERNEL_TEST_REMOTE_FALLBACK";
    struct DropOverride;
    impl Drop for DropOverride {
        fn drop(&mut self) {
            envname::drop_override(KEY);
        }
    }

    let _lock = lock_set_env();
    let _override = DropOverride;
    envname::override_var(KEY, Some("env://[::1"));
    assert!(lookup_env(KEY).unwrap_err().to_string().starts_with("parse"));
    assert_eq!(get_value(KEY, "fallback"), "fallback");
}

#[test]
fn secure_environment_requests_receive_the_registered_trust_roots() {
    struct RestoreRoots(Option<Vec<Vec<u8>>>);
    impl Drop for RestoreRoots {
        fn drop(&mut self) {
            *GLOBAL_ROOT_C_AS.write() = self.0.take();
        }
    }
    use base64::Engine;
    let _restore = RestoreRoots(GLOBAL_ROOT_C_AS.read().clone());
    let roots = vec![base64::engine::general_purpose::STANDARD.decode(TEST_AUTHORITY).unwrap()];
    register_global_c_as(&roots);
    let value = get_env_value_with("env+tls://settings.example:8443/value", "S3LITE_REGION", &|address, _, registered| {
        assert_eq!(address, "https://settings.example:8443/value?key=S3LITE_REGION");
        assert_eq!(registered.as_ref(), Some(&roots));
        Ok("eu-west-3".into())
    }).unwrap();
    assert_eq!(value, ("eu-west-3".into(), String::new(), String::new()));
}

#[test]
fn a_lookup_thread_that_panicked_is_reported_as_an_error() {
    let panicked: std::thread::Result<Result<String>> = Err(Box::new("boom"));
    assert_eq!(join_lookup(panicked).unwrap_err().to_string(), "remote environment lookup panicked");
    assert_eq!(join_lookup(Ok(Ok("v".to_string()))).unwrap(), "v");
    assert_eq!(join_lookup(Ok(Err(anyhow!("fetch failed")))).unwrap_err().to_string(), "fetch failed");
}

#[test]
fn an_env_request_sends_the_requested_name_and_signed_claims_to_the_endpoint() {
    use base64::Engine;

    fn fetch(address: String, token: String, _: Option<Vec<Vec<u8>>>) -> Result<String> {
        assert_eq!(address, "http://settings.example:8000/value?key=S3LITE_REGION");
        let claims = token.split('.').nth(1).unwrap();
        let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(claims).unwrap();
        let claims: serde_json::Value = serde_json::from_slice(&decoded).unwrap();
        assert_eq!(claims["iss"], "reader");
        assert_eq!(claims["sub"], "S3LITE_REGION");
        Ok("eu-west-3".into())
    }

    assert_eq!(
        get_env_value_with("env://reader:token@settings.example:8000/value", "S3LITE_REGION", &fetch).unwrap(),
        ("eu-west-3".into(), "reader".into(), "token".into())
    );
    let malformed = get_env_value_with("env://[::1", "S3LITE_REGION", &fetch).unwrap_err();
    assert!(malformed.to_string().starts_with("parse"));
    let malformed = get_env_value_with("host without scheme", "S3LITE_REGION", &fetch).unwrap_err();
    assert!(malformed.to_string().starts_with("parse"));
    let unsupported = get_env_value_with("ftp://settings.example/value", "S3LITE_REGION", &fetch).unwrap_err();
    assert_eq!(unsupported.to_string(), "invalid arguments");
}

#[tokio::test]
async fn fetched_environment_values_decode_the_body_and_propagate_read_failures() {
    let response: reqwest::Response = http::Response::new("eu-west-3").into();
    assert_eq!(read_remote_value(std::future::ready(Ok(response))).await.unwrap(), "eu-west-3");

    let reset = std::io::Error::from(std::io::ErrorKind::ConnectionReset);
    let broken = reqwest::Body::wrap_stream(futures::stream::iter([Err::<bytes::Bytes, _>(reset)]));
    let response: reqwest::Response = http::Response::new(broken).into();
    let error = read_remote_value(std::future::ready(Ok(response))).await.unwrap_err();
    assert!(error.chain().filter_map(|cause| cause.downcast_ref::<std::io::Error>())
        .any(|error| error.kind() == std::io::ErrorKind::ConnectionReset));

    let invalid = reqwest::Client::new().get("/value").build().unwrap_err();
    let error = read_remote_value(std::future::ready(Err(invalid))).await.unwrap_err();
    assert!(error.downcast_ref::<reqwest::Error>().unwrap().is_builder());
}

#[test]
fn the_signed_token_has_three_url_safe_parts_and_a_stable_signature() {
    let token = sign_env_token("alice", "KEY", "pw");
    let parts: Vec<&str> = token.split('.').collect();
    assert_eq!(parts.len(), 3);
    assert!(parts.iter().all(|part| !part.is_empty() && !part.contains('=') && !part.contains('+') && !part.contains('/')));
    // HS512 produces 64 bytes = 86 base64url characters
    assert_eq!(parts[2].len(), 86);
    // a different password gives a different signature over the same header (the claims differ in exp only by time)
    assert_ne!(sign_env_token("alice", "KEY", "other").split('.').nth(2), parts.get(2).copied());
}

#[test]
fn userinfo_comes_from_the_url_when_the_text_form_does_not_match() {
    let url = url::Url::parse("http://bob:secret@example.com:8080/p").unwrap();
    assert_eq!(fetch_http_constituent_parts(&url), ("bob".to_string(), "secret".to_string(), "http://example.com:8080/p".to_string()));
    let anon = url::Url::parse("http://example.com/p").unwrap();
    assert_eq!(fetch_http_constituent_parts(&anon), (String::new(), String::new(), "http://example.com/p".to_string()));
    let only_user = url::Url::parse("http://bob@example.com/p").unwrap();
    assert_eq!(fetch_http_constituent_parts(&only_user).0, "bob");
}

#[test]
fn the_user_of_the_text_form_may_be_empty() {
    let url = url::Url::parse("http://:secret@example.com/p").unwrap();
    assert_eq!(fetch_http_constituent_parts(&url), (String::new(), "secret".to_string(), "http://example.com/p".to_string()));
}

/// The test authority of the config crate (a public fixture), in DER as base64.
const TEST_AUTHORITY: &str = "MIIBmDCCAT+gAwIBAgIUSLHKEBt2CQK1tQ9EL90n6s8DN3AwCgYIKoZIzj0EAwIwGTEXMBUGA1UEAwwOczNsaXRlIHRlc3QgY2EwIBcNMjYxMTE0MjIzOTA5WhgPMjEyNjEwMjEyMjM5MDlaMBkxFzAVBgNVBAMMDnMzbGl0ZSB0ZXN0IGNhMFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE0pnc3xdokEk8vwmRF8TN5E41V8xQugp3lwk8DIYTU6xxZqDe+IYSB/fDpI3XDTODb3/ssYyAgNlMulI3fgtgy6NjMGEwHQYDVR0OBBYEFDu/m6kuqxxoZLXr295qLYziPg9ZMB8GA1UdIwQYMBaAFDu/m6kuqxxoZLXr295qLYziPg9ZMA8GA1UdEwEB/wQFMAMBAf8wDgYDVR0PAQH/BAQDAgIEMAoGCCqGSM49BAMCA0cAMEQCICtbLnIQ/eVdD1TfA6PRk5Z8slKjsqd5vngRUubVtegmAiAAn4AvLDdYHEgTGqrCCHwbXf1W8LndYZsMeYVwQN8ipw==";

#[test]
fn a_registered_certificate_can_be_used_to_build_an_authenticated_https_request() {
    use base64::Engine;
    let der = base64::engine::general_purpose::STANDARD.decode(TEST_AUTHORITY).unwrap();
    let endpoint = "https://settings.example/lookup?key=S3LITE_VOLUMES";
    let request = build_remote_request(endpoint, "signed-token", Some(vec![der])).unwrap().build().unwrap();
    assert_eq!(request.method(), reqwest::Method::GET);
    assert_eq!(request.url().as_str(), endpoint);
    assert_eq!(request.headers()[reqwest::header::AUTHORIZATION], "Bearer signed-token");
}

#[test]
fn an_invalid_trust_root_fails_during_https_request_setup() {
    let result = build_remote_request("https://settings.example/lookup", "signed-token", Some(vec![vec![1, 2, 3]]));
    let error = result.expect_err("invalid certificate should prevent request construction");
    assert!(error.is_builder(), "{error}");
}

#[test]
fn a_tls_request_setup_failure_falls_back_to_the_cached_value() {
    const CHILD: &str = "S3LITE_KERNEL_TEST_TLS_CACHE_CHILD";
    const CACHED_KEY: &str = "S3L_TLS_REMOTE_KEY";
    const UNCACHED_KEY: &str = "S3L_TLS_REMOTE_UNCACHED_KEY";
    const URL: &str = "env+tls://settings.example/value";
    const TEST: &str = "pkg::env::tests::a_tls_request_setup_failure_falls_back_to_the_cached_value";

    if std::env::var_os(CHILD).is_some() {
        let roots = vec![vec![1, 2, 3]];
        let setup_error = build_remote_request("https://settings.example/value", "token", Some(roots.clone())).unwrap_err();
        assert!(setup_error.is_builder());
        register_global_c_as(&roots);
        assert_eq!(lookup_env(CACHED_KEY).unwrap(), ("cached".to_string(), String::new(), String::new()));
        let error = lookup_env(UNCACHED_KEY).unwrap_err();
        assert!(error.downcast_ref::<reqwest::Error>().unwrap().is_builder());
        return;
    }

    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .env(CHILD, "1")
        .env(CACHED_KEY, URL)
        .env(UNCACHED_KEY, URL)
        .env(format!("_{CACHED_KEY}"), "cached")
        .env_remove(format!("_{UNCACHED_KEY}"))
        .args(["--exact", TEST, "--test-threads=1"])
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&result.stdout);
    assert!(result.status.success() && output.contains("1 passed"), "{output}");
}

#[tokio::test]
async fn an_endpoint_that_never_answers_is_a_connect_error_of_the_request() {
    let closed = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };

    let error = fetch_remote(format!("http://127.0.0.1:{closed}/lookup"), "signed-token".to_string(), None).await.unwrap_err();

    let request = error.downcast_ref::<reqwest::Error>().unwrap();
    assert!(request.is_connect(), "{request}");
}

#[test]
fn what_finds_the_vendor_name_is_read_under_the_default_spellings() {
    const KEY: &str = "S3LITE_coverage_before_vendor";
    const OLDER: &str = "SILO_coverage_before_vendor";
    struct DropOverrides;
    impl Drop for DropOverrides {
        fn drop(&mut self) {
            set_env_on();
            envname::drop_override(KEY);
            envname::drop_override(OLDER);
        }
    }

    let _lock = lock_set_env();
    let _overrides = DropOverrides;
    envname::override_var(KEY, None);
    envname::override_var(OLDER, None);
    assert_eq!(get_value_before_vendor(KEY), "");
    envname::override_var(OLDER, Some(" older	"));
    assert_eq!(get_value_before_vendor(KEY), "older");
    envname::override_var(KEY, Some("primary"));
    assert_eq!(get_value_before_vendor(KEY), "primary");
    set_env_off();
    assert_eq!(get_value_before_vendor(KEY), "");
    set_env_on();
    // a remote value is followed as `get_value` follows it: an unreachable server leaves nothing
    envname::override_var(KEY, Some("env://127.0.0.1:1/value"));
    assert_eq!(get_value_before_vendor(KEY), "");
}
