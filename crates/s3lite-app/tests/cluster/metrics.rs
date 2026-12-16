//! The metrics endpoints of a node: closed without a token, open to a token of the root user.
use crate::node::{root_password, root_user};
use crate::probe::{http_client, status_of};
use s3lite_api::internal::auth;
use serde_json::json;

pub async fn scrapes(address: &str) {
    let http = http_client();
    let token = prometheus_token();
    for path in [
        "/s3lite/prometheus/metrics",
        "/s3lite/v2/metrics/cluster",
        "/s3lite/v2/metrics/node",
        "/s3lite/v2/metrics/bucket",
        "/s3lite/v2/metrics/resource",
        "/s3lite/metrics/v3",
        "/s3lite/metrics/v3?list",
    ] {
        let url = format!("http://{address}{path}");
        assert_eq!(status_of(&http, &url).await, Some(403), "{path}");
        let reply = http.get(&url).bearer_auth(&token).send().await.expect("a reply");
        assert_eq!(reply.status().as_u16(), 200, "{path}");
        let text = reply.text().await.expect("the metrics");
        assert!(text.contains("s3lite_"), "{path}: {text}");
    }
}

fn prometheus_token() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let mut claims = serde_json::Map::new();
    claims.insert("iss".to_string(), json!("prometheus"));
    claims.insert("sub".to_string(), json!(root_user()));
    claims.insert("exp".to_string(), json!(now.expect("the time").as_secs() + 3600));
    auth::jwt_sign_with_access_key(root_user(), &mut claims, root_password())
}
