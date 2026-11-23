use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::base::Result;
use std::time::Duration;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use crate::pkg::credentials::credentials::{Provider, Value};
use crate::types::ErrorResponse;
use crate::xml;
use crate::pkg::credentials::providers::http_resp::HttpResp;

/// Runs `job` on a short lived named thread and waits for it; a panic of the job becomes an error.
pub(crate) fn on_helper_thread(job: Box<dyn FnOnce() -> Result<HttpResp> + Send>) -> Result<HttpResp> {
    std::thread::Builder::new().name("s3client-creds".to_string()).spawn(job).map_err(anyhow::Error::new).and_then(join_helper_thread)
}

/// What the helper thread answered; a panic of the job is an error.
fn join_helper_thread(handle: std::thread::JoinHandle<Result<HttpResp>>) -> Result<HttpResp> {
    match handle.join() {
        Ok(outcome) => outcome,
        Err(payload) => {
            let what = match (payload.downcast_ref::<&str>(), payload.downcast_ref::<String>()) {
                (Some(message), _) => message.to_string(),
                (_, Some(message)) => message.clone(),
                _ => "non-string panic payload".to_string(),
            };
            Err(anyhow!("credentials: http helper thread panicked: {what}"))
        }
    }
}

/// Performs one HTTP request from a helper thread (blocking).
pub(crate) fn blocking_http(method: reqwest::Method, url: &str, headers: Vec<(String, String)>, timeout: Duration) -> Result<HttpResp> {
    let url = url.to_string();
    on_helper_thread(Box::new(move || -> Result<HttpResp> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(anyhow::Error::new);
        runtime.and_then(|rt| {
            let _entered = rt.enter();
            crate::request::new_http_client_with_timeout(timeout).and_then(|client| rt.block_on(fetch(client, method, url, headers)))
        })
    }))
}

/// One request of [`blocking_http`] on the runtime of the helper thread.
async fn fetch(client: reqwest::Client, method: reqwest::Method, url: String, headers: Vec<(String, String)>) -> Result<HttpResp> {
    let mut rb = client.request(method.clone(), &url);
    for (k, value) in headers.iter() {
        rb = rb.header(k.as_str(), value.as_str());
    }
    if method == reqwest::Method::POST || method == reqwest::Method::PUT {
        rb = rb.body(Vec::<u8>::new());
    }
    let response = rb.send().await?;
    let status = response.status().as_u16();
    response.bytes().await.map(|body| HttpResp { status, body: body.to_vec() }).map_err(anyhow::Error::new)
}

fn url_encode(pairs: &[(&str, String)]) -> String {
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    for (k, value) in pairs {
        serializer.append_pair(k, value);
    }
    serializer.finish()
}

pub(super) fn sts_error(status: u16, body: &[u8]) -> anyhow::Error {
    let mut error = ErrorResponse { status_code: status as i32, ..Default::default() };
    if let Ok(root) = xml::parse(body) {
        let err_node = if root.name == "Error" { Some(&root) } else { root.child("Error") };
        if let Some(n) = err_node {
            error.code = n.text_of("Code");
            error.message = n.text_of("Message");
            error.request_id = root.text_of("RequestId");
        }
    }
    if error.code == "" {
        error.code = format!("{status}");
        error.message = String::from_utf8_lossy(body).chars().take(512).collect();
    }
    anyhow::Error::new(error)
}

/// Finds the first descendant element called `name`.
fn find<'a>(n: &'a xml::Node, name: &str) -> Option<&'a xml::Node> {
    if n.name == name {
        return Some(n);
    }
    for child in n.children.iter() {
        if let Some(f) = find(child, name) {
            return Some(f);
        }
    }
    None
}

/// Parses the `Credentials` element of an STS response.
fn parse_sts_credentials(body: &[u8]) -> Result<(Value, Timestamp)> {
    let root = xml::parse(body).map_err(|error| anyhow!(error))?;
    let credentials = find(&root, "Credentials").ok_or_else(|| anyhow!("STS response without Credentials"))?;
    let exp = DateTime::parse_from_rfc3339(credentials.text_of("Expiration").trim()).map(|parsed| parsed.with_timezone(&Utc)).unwrap_or_else(|_| *(Timestamp::now() + chrono::Duration::hours(1)));
    Ok((
        Value { access_key_id: credentials.text_of("AccessKeyId"), secret_access_key: credentials.text_of("SecretAccessKey"), session_token: credentials.text_of("SessionToken"), },
        Timestamp(exp),
    ))
}

/// The AssumeRoleWithWebIdentity call: the token travels in the query of a POST, the answer carries the credentials.
pub(super) fn sts_token_request(endpoint: &str, pairs: Vec<(&str, String)>) -> Result<(Value, Timestamp)> {
    let url = format!("{endpoint}?{}", url_encode(&pairs));
    let response = blocking_http(reqwest::Method::POST, &url, Vec::new(), Duration::from_secs(30))?;
    if response.status != 200 {
        return Err(sts_error(response.status, &response.body));
    }
    parse_sts_credentials(&response.body)
}

pub(super) fn json_credentials(body: &[u8]) -> Result<(Value, Timestamp)> {
    let j: serde_json::Value = serde_json::from_slice(body)?;
    let field = |k: &str| j.get(k).and_then(|value| value.as_str()).unwrap_or("").to_string();
    if let Some(code) = j.get("Code").and_then(|value| value.as_str())
        && code != "Success" && code != "" {
            return Err(anyhow!("{}: {}", code, field("Message")));
        }
    let token = if field("Token") != "" { field("Token") } else { field("SessionToken") };
    let exp = DateTime::parse_from_rfc3339(&field("Expiration")).map(|parsed| parsed.with_timezone(&Utc)).unwrap_or_else(|_| *(Timestamp::now() + chrono::Duration::hours(1)));
    Ok((Value { access_key_id: field("AccessKeyId"), secret_access_key: field("SecretAccessKey"), session_token: token, }, Timestamp(exp)))
}
