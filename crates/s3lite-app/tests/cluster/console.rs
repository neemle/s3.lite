//! The web console of a node: its files, the routes of the application and what it refuses.
use reqwest::Method;
use reqwest::redirect::Policy;
use std::time::Duration;

pub async fn served(address: &str) {
    let base = format!("http://{address}/_console");
    for (path, kind, words) in [
        ("/", "text/html", "console"),
        ("/buckets/vault", "text/html", "console"),
        ("/app.js", "text/javascript", "start();"),
    ] {
        let (status, content_type, text) = asked(Method::GET, &format!("{base}{path}")).await;
        assert_eq!(status, 200, "{path}");
        assert!(content_type.starts_with(kind), "{path}: {content_type}");
        assert!(text.contains(words), "{path}: {text}");
    }
    let head = asked(Method::HEAD, &format!("{base}/app.js")).await;
    assert_eq!((head.0, head.2.as_str()), (200, ""));
    refused(&base).await;
}

async fn refused(base: &str) {
    assert_eq!(asked(Method::GET, base).await.0, 308);
    for (path, status) in [("/missing.js", 404), ("/..%5cindex.html", 400)] {
        assert_eq!(asked(Method::GET, &format!("{base}{path}")).await.0, status, "{path}");
    }
    assert_eq!(asked(Method::POST, &format!("{base}/")).await.0, 405);
}

/// The status, content type and text of a request that follows no redirect.
async fn asked(method: Method, url: &str) -> (u16, String, String) {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(10));
    let request = client.build().expect("a client").request(method, url);
    let reply = request.send().await.expect("a reply");
    let status = reply.status().as_u16();
    let kind = reply.headers().get("content-type");
    let kind = kind
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string();
    (status, kind, reply.text().await.unwrap_or_default())
}
