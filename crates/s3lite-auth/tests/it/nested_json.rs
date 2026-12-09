//! A forged token whose JSON nests through serde_json's private raw-value key is refused, not a stack overflow
//! (RUSTSEC-2026-0650). Each case runs in a child process: an overflow aborts the process it happens in.
use base64::Engine as _;
use s3lite_auth::{jwt, jwt_v4};

const CHILD: &str = "S3LITE_NESTED_JSON_CHILD";
/// The stack of a request worker of the server.
const WORKER_STACK: usize = 2 << 20;

fn in_a_child_process(name: &str, case: fn()) {
    if std::env::var_os(CHILD).is_some() {
        std::thread::Builder::new()
            .stack_size(WORKER_STACK)
            .spawn(case)
            .unwrap()
            .join()
            .unwrap();
        return;
    }
    let filter = format!("nested_json::{name}");
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([filter.as_str(), "--exact"])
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

fn forged(header: &str, claims: &str) -> String {
    let encode = |text: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(text);
    format!("{}.{}.{}", encode(header), encode(claims), encode("signature"))
}

fn forged_header() -> String {
    forged(
        &format!("{{\"alg\":{}}}", nested(20)),
        "{\"sub\":\"x\",\"accessKey\":\"x\"}",
    )
}

fn forged_claims() -> String {
    forged(
        "{\"alg\":\"HS512\"}",
        &format!("{{\"accessKey\":\"x\",\"deep\":{}}}", nested(20)),
    )
}

#[test]
fn a_nested_token_is_refused_by_the_hmac_parsers() {
    in_a_child_process("a_nested_token_is_refused_by_the_hmac_parsers", || {
        for token in [forged_header(), forged_claims()] {
            let mut claims = jwt::MapClaims::default();
            assert!(
                jwt::parse_with_claims(&token, &mut claims, Some(&|_: &jwt::MapClaims| Ok(b"secret".to_vec())))
                    .is_err()
            );
            assert!(
                jwt::parse_with_standard_claims(&token, &mut jwt::StandardClaims::default(), Some(b"secret")).is_err()
            );
            let mut buffer = vec![0; token.len()];
            // The unverified parser answers with the claims or refuses them; it must return.
            let _ = jwt::parse_unverified_map_claims(token.as_bytes(), &mut jwt::MapClaims::default(), &mut buffer);
        }
    });
}

#[test]
fn a_nested_token_is_refused_by_the_web_identity_parser() {
    in_a_child_process("a_nested_token_is_refused_by_the_web_identity_parser", || {
        for token in [forged_header(), forged_claims()] {
            let parser = jwt_v4::Parser::default();
            // The unverified parser answers with the claims or refuses them; it must return.
            let _ = parser.parse_unverified(&token, &mut jwt_v4::MapClaims::new());
        }
    });
}
