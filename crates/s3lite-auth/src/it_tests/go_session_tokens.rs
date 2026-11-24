//! Session token bytes against the real `internal/auth.JWTSignWithAccessKey` (DOS-83). The Go side marshals jwtgo.MapClaims
//! (a Go map: keys sorted at every nesting level) and HMAC-SHA512 is deterministic, so crates/s3lite-auth/tests/fixtures/go_jwtclaims/cases.json
//! (scripts/gen_go_jwtclaims.sh) holds complete tokens. The Rust claims are inserted in REVERSE key order; the port used to
//! serialize them in insertion order, which gave a different (semantically equal) token.
use crate::auth::jwt_sign_with_access_key;
use serde_json::{Map, Value};

const FIXTURE: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_jwtclaims/cases.json"));

// reversed: every object with its keys inserted from the largest to the smallest
fn reversed(value: &Value) -> Value {
    match value {
        Value::Object(object) => {
            let mut keys: Vec<&String> = object.keys().collect();
            keys.sort();
            keys.reverse();
            Value::Object(
                keys.into_iter()
                    .map(|k| (k.clone(), reversed(&object[k])))
                    .collect::<Map<_, _>>(),
            )
        }
        Value::Array(array) => Value::Array(array.iter().map(reversed).collect()),
        other => other.clone(),
    }
}

#[test]
fn session_tokens_match_go() {
    let cases: Vec<Value> = serde_json::from_str(FIXTURE).unwrap();
    assert!(cases.len() >= 4);
    for case in &cases {
        let Value::Object(mut claims) = reversed(&case["claims"]) else {
            panic!("claims")
        };
        let got = jwt_sign_with_access_key(
            case["accessKey"].as_str().unwrap(),
            &mut claims,
            case["secret"].as_str().unwrap(),
        );
        assert_eq!(got, case["token"].as_str().unwrap(), "claims {}", case["claims"]);
    }
}
