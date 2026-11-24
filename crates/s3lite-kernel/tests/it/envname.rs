//! Environment names: `S3LITE_` is the primary spelling, `MINIO_` and `SILO_` are legacy aliases of the same variable.
//! The process environment is shared, so every test holds `LockSetEnv()` and uses names of its own.
use s3lite_kernel::pkg::env::{self, get_value, is_set, list_all};
use s3lite_kernel::pkg::envname;

fn guard() -> parking_lot::MutexGuard<'static, ()> {
    let test_lock_set_env = env::lock_set_env();
    env::set_env_on();
    test_lock_set_env
}

fn clear(stem: &str) {
    // FIXME: Audit that the environment access only happens in single-threaded code.
    ["S3LITE_", "MINIO_", "SILO_", "_S3LITE_", "_MINIO_"].iter().for_each(|prefix| unsafe { std::env::remove_var(format!("{prefix}{stem}")) });
}

#[test]
fn the_primary_name_wins_over_the_aliases() {
    let _g = guard();
    clear("ENVNAME_WIN");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("SILO_ENVNAME_WIN", "oldest") };
    assert_eq!(get_value("S3LITE_ENVNAME_WIN", ""), "oldest", "the oldest alias is read");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("MINIO_ENVNAME_WIN", "upstream") };
    assert_eq!(get_value("S3LITE_ENVNAME_WIN", ""), "upstream", "MINIO_ beats SILO_");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_ENVNAME_WIN", "primary") };
    assert_eq!(get_value("S3LITE_ENVNAME_WIN", ""), "primary", "S3LITE_ beats both");
    assert_eq!(get_value("MINIO_ENVNAME_WIN", ""), "primary", "a legacy key resolves to the same variable");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_ENVNAME_WIN", "  ") };
    assert_eq!(get_value("S3LITE_ENVNAME_WIN", ""), "upstream", "a blank primary value does not shadow an alias");
    clear("ENVNAME_WIN");
    assert!(!is_set("S3LITE_ENVNAME_WIN"));
}

#[test]
fn an_alias_alone_is_enough_for_every_reader() {
    let _g = guard();
    clear("ENVNAME_ALIAS");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("MINIO_ENVNAME_ALIAS", "7") };
    assert!(is_set("S3LITE_ENVNAME_ALIAS"));
    assert_eq!(env::get_int("S3LITE_ENVNAME_ALIAS", 1).unwrap(), 7);
    assert_eq!(envname::var("S3LITE_ENVNAME_ALIAS").as_deref(), Some("7"));
    assert!(envname::var_os("S3LITE_ENVNAME_ALIAS").is_some());
    clear("ENVNAME_ALIAS");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("_MINIO_ENVNAME_ALIAS", "dbg") };
    assert_eq!(envname::var("_S3LITE_ENVNAME_ALIAS").as_deref(), Some("dbg"), "debug switches follow the same rule");
    clear("ENVNAME_ALIAS");
}

#[test]
fn dynamic_target_names_work_with_both_prefixes() {
    let _g = guard();
    clear("ENVNAME_NOTIFY_ENABLE_primary");
    clear("ENVNAME_NOTIFY_ENABLE_legacy");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_ENVNAME_NOTIFY_ENABLE_primary", "on") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("MINIO_ENVNAME_NOTIFY_ENABLE_legacy", "on") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("SILO_ENVNAME_NOTIFY_ENABLE_primary", "off") };
    let mut names = list_all("S3LITE_ENVNAME_NOTIFY_ENABLE_");
    names.sort();
    assert_eq!(names, ["S3LITE_ENVNAME_NOTIFY_ENABLE_legacy", "S3LITE_ENVNAME_NOTIFY_ENABLE_primary"], "one entry per variable, primary spelling");
    assert_eq!(list_all("MINIO_ENVNAME_NOTIFY_ENABLE_").len(), 2, "the prefix may be given in a legacy spelling");
    assert_eq!(get_value("S3LITE_ENVNAME_NOTIFY_ENABLE_legacy", ""), "on");
    assert_eq!(get_value("S3LITE_ENVNAME_NOTIFY_ENABLE_primary", ""), "on", "the primary spelling beats the SILO_ one");
    clear("ENVNAME_NOTIFY_ENABLE_primary");
    clear("ENVNAME_NOTIFY_ENABLE_legacy");
}

#[test]
fn set_var_stores_the_primary_spelling_and_remove_var_clears_all() {
    let _g = guard();
    clear("ENVNAME_SET");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("MINIO_ENVNAME_SET", "from-shell") };
    envname::set_var("MINIO_ENVNAME_SET", "from-file");
    assert_eq!(std::env::var("S3LITE_ENVNAME_SET").unwrap(), "from-file");
    assert_eq!(get_value("S3LITE_ENVNAME_SET", ""), "from-file", "what was stored wins over the inherited alias");
    envname::remove_var("S3LITE_ENVNAME_SET");
    assert!(std::env::var_os("MINIO_ENVNAME_SET").is_none() && std::env::var_os("S3LITE_ENVNAME_SET").is_none());
}

#[test]
fn a_remote_value_is_requested_under_the_spelling_that_carries_it() {
    use std::io::{Read, Write};
    let _g = guard();
    clear("ENVNAME_REMOTE");
    let tcp_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = tcp_listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = tcp_listener.accept().unwrap();
        let mut buffer = vec![0u8; 8192];
        let n = stream.read(&mut buffer).unwrap();
        let body = "remote-value";
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
        String::from_utf8_lossy(&buffer[..n]).to_string()
    });
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("MINIO_ENVNAME_REMOTE", format!("env://u:p@127.0.0.1:{port}/v1/getenv")) };
    assert_eq!(get_value("S3LITE_ENVNAME_REMOTE", ""), "remote-value");
    let request = server.join().unwrap();
    assert!(request.contains("key=MINIO_ENVNAME_REMOTE"), "the remote server is asked for the name the operator set: {request}");
    clear("ENVNAME_REMOTE");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::remove_var("_MINIO_ENVNAME_REMOTE") };
}

#[test]
fn the_deprecation_notice_lists_names_and_never_a_value() {
    let _g = guard();
    clear("ENVNAME_WARN_A");
    clear("ENVNAME_WARN_B");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("MINIO_ENVNAME_WARN_A", "secret-value-a") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("MINIO_ENVNAME_WARN_B", "secret-value-b") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_ENVNAME_WARN_B", "secret-value-c") };
    let text = envname::legacy_warning(&[]).expect("legacy names are set");
    assert!(text.contains("MINIO_ENVNAME_WARN_A") && text.contains("S3LITE_ENVNAME_WARN_A"), "{text}");
    assert!(text.contains("ignored because the S3LITE_ name is set too") && text.contains("MINIO_ENVNAME_WARN_B"), "{text}");
    assert!(!text.contains("secret-value"), "values never reach the notice: {text}");
    clear("ENVNAME_WARN_A");
    clear("ENVNAME_WARN_B");
}

#[test]
fn legacy_names_seen_in_an_env_file_are_reported_as_used() {
    let _g = guard();
    clear("ENVNAME_FILE");
    envname::set_var("MINIO_ENVNAME_FILE", "v"); // stored under the primary spelling, as the env file loader does
    let test_legacy_use = envname::legacy_use(&["MINIO_ENVNAME_FILE".to_string()]);
    assert!(test_legacy_use.used.contains(&"MINIO_ENVNAME_FILE".to_string()), "{test_legacy_use:?}");
    assert!(!test_legacy_use.shadowed.contains(&"MINIO_ENVNAME_FILE".to_string()));
    clear("ENVNAME_FILE");
}

#[test]
fn an_override_stands_in_for_the_process_environment_for_every_reader_of_the_module() {
    let _g = guard();
    envname::override_var("S3LITE_ENVNAME_OVERRIDE", Some("from-the-test"));
    envname::override_var("S3LITE_ENVNAME_HIDDEN", None);
    assert_eq!(envname::var("S3LITE_ENVNAME_OVERRIDE").as_deref(), Some("from-the-test"));
    assert_eq!(envname::var("MINIO_ENVNAME_OVERRIDE").as_deref(), Some("from-the-test"), "under every spelling");
    assert!(envname::all_vars_os().iter().any(|(name, value)| name == "S3LITE_ENVNAME_OVERRIDE" && value == "from-the-test"));
    // a variable of the process that the test hides is gone for the readers, and comes back with the override taken back
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_ENVNAME_HIDDEN", "real") };
    assert!(envname::var("S3LITE_ENVNAME_HIDDEN").is_none());
    assert!(!envname::all_vars_os().iter().any(|(name, _)| name == "S3LITE_ENVNAME_HIDDEN"));
    envname::drop_override("S3LITE_ENVNAME_HIDDEN");
    assert_eq!(envname::var("S3LITE_ENVNAME_HIDDEN").as_deref(), Some("real"));
    // what the process sets or removes of an overridden variable is what the readers see; a variable without override is untouched
    envname::set_var("S3LITE_ENVNAME_OVERRIDE", "set-by-the-process");
    assert_eq!(envname::var("S3LITE_ENVNAME_OVERRIDE").as_deref(), Some("set-by-the-process"));
    envname::set_var("S3LITE_ENVNAME_PLAIN", "plain");
    assert_eq!(envname::var("S3LITE_ENVNAME_PLAIN").as_deref(), Some("plain"));
    envname::remove_var("S3LITE_ENVNAME_OVERRIDE");
    assert!(envname::var("S3LITE_ENVNAME_OVERRIDE").is_none());
    envname::remove_var("S3LITE_ENVNAME_PLAIN");
    assert!(envname::var("S3LITE_ENVNAME_PLAIN").is_none());
    // a variable that already holds the value, and one that is not set, are left alone
    envname::set_var("S3LITE_ENVNAME_PLAIN", "again");
    envname::set_var("S3LITE_ENVNAME_PLAIN", "again");
    assert_eq!(envname::var("S3LITE_ENVNAME_PLAIN").as_deref(), Some("again"));
    envname::remove_var("S3LITE_ENVNAME_PLAIN");
    envname::remove_var("S3LITE_ENVNAME_PLAIN");
    assert!(envname::var("S3LITE_ENVNAME_PLAIN").is_none());
    envname::clear_overrides();
    assert!(envname::var("S3LITE_ENVNAME_OVERRIDE").is_none());
    clear("ENVNAME_HIDDEN");
}
