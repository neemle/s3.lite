//! s3s parses the policy of a browser form upload before it authenticates the request. A policy that nests through
//! serde_json's private raw-value key is refused there, not a stack overflow (RUSTSEC-2026-0650). The case runs in a
//! child process: an overflow aborts the process it happens in.

const CHILD: &str = "S3LITE_NESTED_POLICY_CHILD";

/// `layers` documents of 120 nested arrays, each one the string behind the raw-value key of the next.
fn nested(layers: usize) -> String {
    let mut document = "1".to_string();
    for _ in 0..layers {
        let inner = format!("{}{document}{}", "[".repeat(120), "]".repeat(120))
            .replace('\\', "\\u005c")
            .replace('"', "\\u0022");
        document = format!("{{\"$serde_json::private::RawValue\":\"{inner}\"}}");
    }
    document
}

fn parse() {
    let policy = format!(
        "{{\"expiration\":\"2099-01-01T00:00:00.000Z\",\"conditions\":[[{}]]}}",
        nested(40)
    );
    assert!(s3s::post_policy::PostPolicy::from_json(&policy).is_err());
}

#[test]
fn a_nested_post_policy_is_refused() {
    if std::env::var_os(CHILD).is_some() {
        std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(parse)
            .unwrap()
            .join()
            .unwrap();
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["tests::post_policy_nesting::a_nested_post_policy_is_refused", "--exact"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && report.contains("1 passed"),
        "{:?}\n{report}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}
