use s3lite_kernel::pkg::env::{envname, fetch_http_constituent_parts, get_env_value_from_http, get_env_value_with, lookup_env_with};

#[test]
fn a_remote_configuration_path_keeps_its_host_port_and_at_sign() {
    let endpoint = "http://settings.example:8080/config/@group";
    let parsed = url::Url::parse(endpoint).unwrap();
    let (username, password, address) = fetch_http_constituent_parts(&parsed);

    assert!(username.is_empty());
    assert!(password.is_empty());
    assert_eq!(address, endpoint);
}

#[test]
fn remote_configuration_credentials_leave_the_request_endpoint_unchanged() {
    let parsed = url::Url::parse("https://reader:p%40ss@settings.example:8443/config/@group").unwrap();
    assert_eq!(
        fetch_http_constituent_parts(&parsed),
        ("reader".into(), "p%40ss".into(), "https://settings.example:8443/config/@group".into())
    );
}

#[test]
fn malformed_remote_configuration_endpoints_keep_credentials_out_of_errors() {
    let error = get_env_value_from_http(
        "env+tls://reader:example-password@[invalid/config",
        "S3LITE_DNS_WEBHOOK_ENDPOINT",
    )
    .unwrap_err();

    assert_eq!(error.to_string(), "parse environment endpoint: invalid IPv6 address");
}

#[test]
fn the_remote_configuration_key_preserves_existing_query_parameters() {
    let (value, _, _) = get_env_value_with(
        "env+tls://settings.example/vars?tenant=reports#configuration",
        "S3LITE_REGION",
        &|request_url, _, _| {
            assert_eq!(request_url, "https://settings.example/vars?tenant=reports&key=S3LITE_REGION");
            Ok("eu-west-1".into())
        },
    )
    .unwrap();

    assert_eq!(value, "eu-west-1");
}

#[test]
fn the_remote_configuration_lookup_replaces_keys_in_the_configured_url() {
    let (value, _, _) = get_env_value_with(
        "env+tls://settings.example/vars?key=S3LITE_SITE_NAME&tenant=backup%20ops&%6Bey=S3LITE_SITE_REGION",
        "S3LITE_REGION",
        &|request_url, _, _| {
            assert_eq!(request_url, "https://settings.example/vars?tenant=backup%20ops&key=S3LITE_REGION");
            Ok("eu-west-1".into())
        },
    )
    .unwrap();

    assert_eq!(value, "eu-west-1");
}

#[test]
fn mixed_case_webhook_schemes_resolve_over_the_matching_http_transport() {
    const KEY: &str = "S3LITE_SITE_REGION";
    struct RestoreOverride;
    impl Drop for RestoreOverride {
        fn drop(&mut self) {
            envname::drop_override(KEY);
        }
    }

    let _restore = RestoreOverride;
    for (configured, expected) in [
        ("ENV://settings.example/vars/Region", "http://settings.example/vars/Region?key=S3LITE_SITE_REGION"),
        ("Env+TLS://settings.example/vars/Region", "https://settings.example/vars/Region?key=S3LITE_SITE_REGION"),
    ] {
        envname::override_var(KEY, Some(configured));
        let (value, _, _) = lookup_env_with(
            KEY,
            &|endpoint, key| {
                get_env_value_with(endpoint, key, &|request_url, _, _| {
                    assert_eq!(request_url, expected);
                    Ok("eu-west-1".into())
                })
            },
            &|_| panic!("a successful webhook lookup does not read the fallback"),
            &mut |name, value| assert_eq!((name, value), ("_S3LITE_SITE_REGION", std::ffi::OsStr::new("eu-west-1"))),
        )
        .unwrap();

        assert_eq!(value, "eu-west-1");
    }
}

#[test]
fn padded_server_volume_values_still_resolve_the_webhook() {
    const KEY: &str = "S3LITE_VOLUMES";
    struct RestoreOverride;
    impl Drop for RestoreOverride {
        fn drop(&mut self) {
            envname::drop_override(KEY);
        }
    }

    let _restore = RestoreOverride;
    envname::override_var(KEY, Some(" \tenv+tls://settings.example/volumes \n"));
    let volumes = lookup_env_with(
        KEY,
        &|endpoint, key| {
            assert_eq!((endpoint, key), ("env+tls://settings.example/volumes", KEY));
            Ok(("/mnt/disk1 /mnt/disk2".into(), String::new(), String::new()))
        },
        &|_| panic!("a successful webhook lookup does not read the fallback"),
        &mut |name, value| assert_eq!((name, value), ("_S3LITE_VOLUMES", std::ffi::OsStr::new("/mnt/disk1 /mnt/disk2"))),
    )
    .unwrap();

    assert_eq!(volumes.0, "/mnt/disk1 /mnt/disk2");
}

#[test]
fn escaped_webhook_credentials_sign_the_token_with_the_original_password() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::Sha512;

    let (value, username, password) = get_env_value_with(
        "env+tls://ops%2Breader:p%40ss+word@settings.example/vars",
        "S3LITE_REGION",
        &|_, token, _| {
            let (signed, signature) = token.rsplit_once('.').unwrap();
            let verification_key = b"p@ss+word";
            let mut mac = <Hmac<Sha512> as KeyInit>::new_from_slice(verification_key).unwrap();
            mac.update(signed.as_bytes());
            mac.verify_slice(&URL_SAFE_NO_PAD.decode(signature).unwrap()).unwrap();

            let (_, claims) = signed.split_once('.').unwrap();
            let claims: serde_json::Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).unwrap()).unwrap();
            assert_eq!(claims["iss"], "ops+reader");
            Ok("eu-west-1".into())
        },
    )
    .unwrap();

    assert_eq!((value.as_str(), username.as_str(), password.as_str()), ("eu-west-1", "ops+reader", "p@ss+word"));
}

#[test]
fn malformed_webhook_credential_escapes_fail_before_fetching() {
    for endpoint in [
        "env+tls://ops%zz:password@settings.example/vars",
        "env+tls://ops:pass%zz@settings.example/vars",
    ] {
        let error = get_env_value_with(endpoint, "S3LITE_REGION", &|_, _, _| {
            Ok("unexpected webhook reply".into())
        })
        .unwrap_err();

        assert_eq!(error.to_string(), "invalid escape in environment endpoint credentials");
    }
}
