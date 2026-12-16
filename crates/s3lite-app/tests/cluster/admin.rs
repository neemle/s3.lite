//! Signed calls of a node over HTTP: its admin API and the S3 calls the client of the tests has no method for.
use crate::server::{ROOT_PASSWORD, ROOT_USER};
use s3lite_api::s3_client::signer::{SignParams, SignRequest, sign_v4};
use sha2::{Digest, Sha256};
use std::time::Duration;

/// How long a streamed reply is read.
const STREAM_LIMIT: Duration = Duration::from_secs(8);

/// One node and the credentials the calls are signed with.
pub struct Node<'a> {
    pub address: &'a str,
}

impl Node<'_> {
    /// The signed request of `method /api/v1<path>?<query>` with the body.
    fn request(&self, method: &str, target: &str, body: &str) -> reqwest::RequestBuilder {
        self.signed(method, &format!("/api/v1{target}"), body.as_bytes())
    }

    fn signed(&self, method: &str, target: &str, body: &[u8]) -> reqwest::RequestBuilder {
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let pair = |part: &str| {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            (key.to_string(), value.to_string())
        };
        let hash = hex::encode(Sha256::digest(body));
        let mut sign = SignRequest {
            method: method.to_string(),
            host: self.address.to_string(),
            path: path.to_string(),
            query: query.split('&').filter(|part| !part.is_empty()).map(pair).collect(),
            headers: vec![("X-Amz-Content-Sha256".to_string(), hash.clone())],
        };
        let params = SignParams::new(ROOT_USER, ROOT_PASSWORD, "", "us-east-1");
        sign_v4(&mut sign, &params, &hash, s3lite_time::Timestamp::now());
        let url = format!("http://{}{target}", self.address);
        let method = method.parse::<reqwest::Method>().expect("a method");
        let client = reqwest::Client::builder().no_proxy().build().expect("a client");
        let request = client
            .request(method, url)
            .timeout(Duration::from_secs(120))
            .body(body.to_vec());
        sign.headers
            .iter()
            .fold(request, |request, (name, value)| request.header(name, value))
    }

    /// The status and the whole reply of a call.
    pub async fn call(&self, method: &str, target: &str, body: &str) -> (u16, String) {
        let response = self
            .request(method, target, body)
            .send()
            .await
            .expect("a reply of the node");
        let status = response.status().as_u16();
        let text = response.text().await.unwrap_or_default();
        eprintln!("REPLY {method} {target} {status} {:?}", text.chars().take(1500).collect::<String>());
        (status, text)
    }

    /// The status of an S3 call `method <path>?<query>`.
    pub async fn s3(&self, method: &str, target: &str, body: &str) -> u16 {
        let response = self
            .signed(method, target, body.as_bytes())
            .send()
            .await
            .expect("a reply of the node");
        let status = response.status().as_u16();
        let text = response.text().await.unwrap_or_default();
        eprintln!("REPLY S3 {method} {target} {status} {:?}", text.chars().take(1500).collect::<String>());
        status
    }

    /// Exports the metadata of the buckets and imports the archive again.
    pub async fn round_trip_metadata(&self) {
        let export = self
            .signed("GET", "/api/v1/bucket-metadata", b"")
            .send()
            .await
            .expect("an export");
        assert_eq!(export.status().as_u16(), 200);
        let archive = export.bytes().await.expect("the archive");
        let import = self
            .signed("PUT", "/api/v1/bucket-metadata", &archive)
            .send()
            .await
            .expect("an import");
        let status = import.status().as_u16();
        let report = import.text().await.unwrap_or_default();
        assert_eq!(status, 200, "{report}");
        assert!(report.contains("vault"), "{report}");
    }

    /// The reply of a call that succeeds.
    pub async fn done(&self, method: &str, target: &str, body: &str) -> String {
        let (status, text) = self.call(method, target, body).await;
        assert_eq!(status, 200, "{method} {target}: {text}");
        text
    }

    /// The status of a streaming call and what it sends before it ends or the time is over.
    pub async fn streamed(&self, method: &str, target: &str) -> (u16, String) {
        let mut response = self
            .request(method, target, "")
            .send()
            .await
            .expect("a reply of the node");
        let status = response.status().as_u16();
        let mut seen = Vec::new();
        let read = async {
            while let Ok(Some(chunk)) = response.chunk().await {
                seen.extend_from_slice(&chunk);
            }
        };
        let ended = tokio::time::timeout(STREAM_LIMIT, read).await.is_ok();
        eprintln!("REPLY STREAM {method} {target} {status} ended={ended} len={} {:?}", seen.len(), String::from_utf8_lossy(&seen).trim().chars().take(1500).collect::<String>());
        (status, String::from_utf8_lossy(&seen).into_owned())
    }
}
