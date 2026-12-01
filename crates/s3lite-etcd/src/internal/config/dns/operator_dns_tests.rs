use super::*;
use std::collections::VecDeque;
use std::future::{Ready, ready};
use std::sync::Mutex;

fn operator(endpoint: &str) -> OperatorDNS {
    OperatorDNS {
        http_client: reqwest::Client::new(),
        endpoint: endpoint.to_owned(),
        root_c_as: None,
        username: String::new(),
        password: String::new(),
    }
}

fn response(code: u16, body: &'static str) -> reqwest::Response {
    http::Response::builder()
        .status(code)
        .header("content-length", body.len())
        .body(body)
        .unwrap()
        .into()
}

struct Replies(Mutex<VecDeque<(&'static str, Result<reqwest::Response>)>>);

impl Replies {
    fn new(replies: Vec<(&'static str, Result<reqwest::Response>)>) -> Self {
        Self(Mutex::new(replies.into()))
    }

    fn send(&self) -> impl Fn(reqwest::Request) -> Ready<Result<reqwest::Response>> + '_ {
        |request| {
            let (query, reply) = self.0.lock().unwrap().pop_front().expect("unexpected operator request");
            assert_eq!(request.url().query(), Some(query));
            ready(reply)
        }
    }

    fn assert_drained(self) {
        assert!(self.0.into_inner().unwrap().is_empty());
    }
}

#[test]
fn operator_requests_keep_query_options_and_attach_auth_only_for_complete_credentials() {
    let mut dns = operator("https://dns.example/buckets?region=west");
    authentication("dns-unit-user".into(), String::new())(&mut dns);
    let request = dns.request("hourly", false).unwrap();
    assert_eq!(request.url().query(), Some("bucket=hourly&delete=false&region=west"));
    assert_eq!(request.method(), reqwest::Method::POST);
    assert_eq!(request.timeout(), Some(&DEFAULT_OPERATOR_CONTEXT_TIMEOUT));
    assert!(request.headers().get("Authorization").is_none());

    authentication("dns-unit-user".into(), "unit-password".into())(&mut dns);
    let request = dns.request("daily", true).unwrap();
    assert!(
        request.headers()["Authorization"]
            .to_str()
            .unwrap()
            .starts_with("Bearer ")
    );
    assert_eq!(
        dns.endpoint("daily", true).unwrap(),
        "https://dns.example/buckets?bucket=daily&delete=true&region=west"
    );
}

#[test]
fn webhook_tokens_currently_keep_the_legacy_expiry_pending_dos_186() {
    let mut dns = operator("https://dns.example/buckets");
    let secret = "fixture-webhook-secret";
    authentication("dns-unit-user".into(), secret.into())(&mut dns);
    let request = dns.request("catalog", false).unwrap();
    let bearer = request.headers()["Authorization"]
        .to_str()
        .unwrap()
        .strip_prefix("Bearer ")
        .unwrap();
    let key = jsonwebtoken::DecodingKey::from_secret(secret.as_bytes());
    let validation = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::HS512);
    let token = jsonwebtoken::decode::<serde_json::Value>(bearer, &key, &validation).unwrap();
    assert_eq!(token.claims["exp"], 15i64 * 60 * 1_000_000_000);
}

#[tokio::test]
async fn operator_replies_distinguish_success_bucket_conflict_and_invalid_names() {
    let dns = operator("https://dns.example/buckets");
    let replies = Replies::new(vec![
        ("bucket=hourly&delete=false", Ok(response(200, "registered"))),
        ("bucket=hourly&delete=false", Ok(response(409, "existing bucket"))),
        ("bucket=UPPER&delete=false", Ok(response(400, "invalid bucket name"))),
    ]);
    dns.put_with("hourly", replies.send()).await.unwrap();
    let conflict = dns.put_with("hourly", replies.send()).await.unwrap_err();
    assert!(conflict.downcast_ref::<ErrBucketConflict>().is_some());
    assert!(conflict.to_string().contains("existing bucket"));
    let invalid = dns.put_with("UPPER", replies.send()).await.unwrap_err();
    assert!(invalid.downcast_ref::<ErrInvalidBucketName>().is_some());
    assert!(invalid.to_string().contains("UPPER invalid bucket name"));
    replies.assert_drained();
}

#[tokio::test]
async fn a_failed_operator_send_attempts_removal_and_returns_the_failed_removal_when_applicable() {
    let dns = operator("https://dns.example/buckets");
    for deletion_status in [200, 503] {
        let replies = Replies::new(vec![
            (
                "bucket=daily&delete=false",
                Err(anyhow!("connection reset during create")),
            ),
            (
                "bucket=daily&delete=true",
                Ok(response(deletion_status, "removal response")),
            ),
        ]);
        let failure = dns.put_with("daily", replies.send()).await.unwrap_err();
        replies.assert_drained();
        if deletion_status == 200 {
            assert_eq!(failure.to_string(), "connection reset during create");
        } else {
            assert!(failure.to_string().contains("failed with status 503"));
            assert!(failure.downcast_ref::<super::super::Error>().is_some());
        }
    }
}

#[tokio::test]
async fn malformed_urls_and_unavailable_webhooks_are_reported() {
    let invalid = operator("invalid-absolute-url");
    let empty = Replies::new(Vec::new());
    assert!(invalid.endpoint("daily", false).is_err());
    assert!(invalid.put("daily").await.is_err());
    assert!(invalid.delete("daily").await.is_err());
    assert!(invalid.put_with("daily", empty.send()).await.is_err());
    assert!(invalid.delete_with("daily", &empty.send()).await.is_err());

    let dns = operator("https://dns.example/buckets");
    let failed = Replies::new(vec![("bucket=daily&delete=true", Err(anyhow!("webhook unavailable")))]);
    let error = dns.delete_with("daily", &failed.send()).await.unwrap_err();
    assert_eq!(error.to_string(), "webhook unavailable");
    failed.assert_drained();
}

#[tokio::test]
async fn operator_store_refuses_unsupported_schemes_and_operations() {
    let unsupported = operator("file:///local/file");
    assert!(unsupported.put("daily").await.is_err());
    assert!(unsupported.delete("daily").await.is_err());
    assert_eq!(
        unsupported
            .delete_record(SrvRecord::default())
            .await
            .unwrap_err()
            .downcast_ref(),
        Some(&DnsError::NotImplemented)
    );
    assert_eq!(
        unsupported.list_all().await.unwrap_err().downcast_ref(),
        Some(&DnsError::NotImplemented)
    );
    assert_eq!(
        unsupported.get_value("daily").await.unwrap_err().downcast_ref(),
        Some(&DnsError::NotImplemented)
    );
    unsupported.close().await.unwrap();
}

#[test]
fn operator_construction_checks_the_endpoint_and_accepts_custom_trust_roots() {
    assert!(new_operator_dns("", Vec::new()).is_err());
    let store = new_operator_dns(
        "https://dns.example/buckets",
        vec![root_c_as(Arc::new(rustls::RootCertStore::empty()))],
    )
    .unwrap();
    assert_eq!(store.string(), "webhookDNS");
    let invalid = reqwest::Client::builder().user_agent("line\nbreak");
    assert!(new_operator_dns_with(invalid, "https://dns.example/buckets", Vec::new()).is_err());
}
