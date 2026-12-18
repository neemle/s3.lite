//! Signed calls of a node over HTTP: its admin API and the S3 calls the client of the tests has no method for.
use crate::node::{root_password, root_user};
use s3lite_api::s3_client::signer::{SignParams, SignRequest, sign_v4};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::time::Duration;

/// How long a streamed reply may take to end, or to send what the test waits for.
const STREAM_LIMIT: Duration = Duration::from_secs(120);

pub fn json_of(text: &str) -> Value {
    serde_json::from_str(text.trim()).unwrap_or_else(|error| panic!("{error}: {text}"))
}

/// The documents of a reply with one of them per line; blank lines keep the connection alive.
pub fn lines_of(text: &str) -> Vec<Value> {
    let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    lines.map(json_of).collect()
}

/// The standard base64 of the bytes, for the checksum header some S3 calls must have.
fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let group = |chunk: &[u8]| {
        let padded = [0, 1, 2].map(|at| u32::from(chunk.get(at).copied().unwrap_or(0)));
        let word = (padded[0] << 16) | (padded[1] << 8) | padded[2];
        let digit = |at: usize| {
            let value = (word >> (18 - 6 * at)) & 63;
            if at <= chunk.len() {
                char::from(DIGITS[value as usize])
            } else {
                '='
            }
        };
        (0..4).map(digit).collect::<String>()
    };
    bytes.chunks(3).map(group).collect()
}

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
        self.signed_with(method, target, body, &[])
    }

    fn signed_with(&self, method: &str, target: &str, body: &[u8], extra: &[(&str, &str)]) -> reqwest::RequestBuilder {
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
            headers: vec![
                ("X-Amz-Content-Sha256".to_string(), hash.clone()),
                ("X-Amz-Checksum-Sha256".to_string(), base64(&Sha256::digest(body))),
            ],
        };
        let owned = |(name, value): &(&str, &str)| (name.to_string(), value.to_string());
        sign.headers.extend(extra.iter().map(owned));
        let params = SignParams::new(root_user(), root_password(), "", "us-east-1");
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
        (status, response.text().await.unwrap_or_default())
    }

    /// The status and the reply of an S3 call `method <path>?<query>`.
    pub async fn s3(&self, method: &str, target: &str, body: &str) -> (u16, String) {
        let response = self
            .signed(method, target, body.as_bytes())
            .send()
            .await
            .expect("a reply of the node");
        let status = response.status().as_u16();
        (status, response.text().await.unwrap_or_default())
    }

    /// The reply of an S3 call answered with `status`.
    pub async fn s3_done(&self, status: u16, method: &str, target: &str, body: &str) -> String {
        let (answered, text) = self.s3(method, target, body).await;
        assert_eq!(answered, status, "{method} {target}: {text}");
        text
    }

    /// Makes a bucket that locks its objects.
    pub async fn locked_bucket(&self, name: &str) {
        let lock = [("X-Amz-Bucket-Object-Lock-Enabled", "true")];
        let made = self.signed_with("PUT", &format!("/{name}"), b"", &lock).send().await;
        assert_eq!(made.expect("a reply of the node").status().as_u16(), 200, "{name}");
    }

    /// An import that is refused: its status and the reply.
    pub async fn refused_import(&self, archive: &[u8]) -> (u16, String) {
        let import = self.signed("PUT", "/api/v1/bucket-metadata", archive).send().await;
        let import = import.expect("an import");
        let status = import.status().as_u16();
        (status, import.text().await.unwrap_or_default())
    }

    /// The archive with the metadata of the buckets.
    pub async fn export(&self) -> Vec<u8> {
        let export = self.signed("GET", "/api/v1/bucket-metadata", b"").send().await;
        let export = export.expect("an export");
        assert_eq!(export.status().as_u16(), 200);
        export.bytes().await.expect("the archive").to_vec()
    }

    /// Imports the archive of an export; the report of it.
    pub async fn import(&self, archive: &[u8]) -> Value {
        let import = self.signed("PUT", "/api/v1/bucket-metadata", archive).send().await;
        let import = import.expect("an import");
        let status = import.status().as_u16();
        let report = import.text().await.unwrap_or_default();
        assert_eq!(status, 200, "{report}");
        json_of(&report)
    }

    /// The reply of a call that succeeds.
    pub async fn done(&self, method: &str, target: &str, body: &str) -> String {
        let (status, text) = self.call(method, target, body).await;
        assert_eq!(status, 200, "{method} {target}: {text}");
        text
    }

    async fn opened(&self, method: &str, target: &str) -> reqwest::Response {
        let response = self.request(method, target, "").send().await;
        let response = response.expect("a reply of the node");
        assert_eq!(response.status().as_u16(), 200, "{method} {target}");
        response
    }

    /// The whole reply of a streaming call that ends by itself.
    pub async fn finished(&self, method: &str, target: &str) -> String {
        let response = self.opened(method, target).await;
        let read = tokio::time::timeout(STREAM_LIMIT, response.text()).await;
        read.expect("the stream ends").expect("the whole stream")
    }

    /// Reads a stream that has no end until what it has sent is enough; the text read.
    pub async fn followed(&self, target: &str, enough: impl Fn(&str) -> bool) -> String {
        let mut response = self.opened("GET", target).await;
        let mut seen = Vec::new();
        let read = async {
            while !enough(&String::from_utf8_lossy(&seen)) {
                match response.chunk().await {
                    Ok(Some(chunk)) => seen.extend_from_slice(&chunk),
                    end => panic!("{target} closed ({end:?}) after {}", String::from_utf8_lossy(&seen)),
                }
            }
        };
        let found = tokio::time::timeout(STREAM_LIMIT, read).await;
        assert!(found.is_ok(), "{target}: {}", String::from_utf8_lossy(&seen));
        String::from_utf8_lossy(&seen).into_owned()
    }
}
