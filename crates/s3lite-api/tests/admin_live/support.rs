//! A server of the services layer and the signed (SigV4) calls of its admin and STS surfaces.
use axum::body::Body;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use s3lite_api::cmd::{AppState, admin_routes, sts_routes};
use s3lite_s3client::signer::{SignParams, SignRequest, sign_v4_with};
use s3lite_testkit::services_server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use s3lite_time::Timestamp;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower::ServiceExt;

const HOST: &str = "localhost:9000";
/// Everything but the unreserved characters is escaped in a query value.
const QUERY: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');

/// The keys a request is signed with.
#[derive(Clone)]
pub struct Keys {
    pub access: String,
    pub secret: String,
    pub token: String,
}

impl Keys {
    pub fn new(access: &str, secret: &str) -> Keys {
        Keys {
            access: access.to_string(),
            secret: secret.to_string(),
            token: String::new(),
        }
    }

    pub fn root() -> Keys {
        Keys::new(ROOT_ACCESS_KEY, ROOT_SECRET_KEY)
    }
}

/// The reply of a call.
pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|error| panic!("no JSON ({error}): {}", self.text()))
    }

    /// The body of a 200 reply.
    pub fn done(self) -> Reply {
        assert_eq!(self.status, 200, "{}", self.text());
        self
    }

    /// The status of a refused call, with the JSON error message.
    pub fn refused(&self, status: u16) -> String {
        assert_eq!(self.status, status, "{}", self.text());
        let message = self.json()["error"].as_str().unwrap_or_default().to_string();
        assert!(!message.is_empty(), "an error message: {}", self.text());
        message
    }
}

/// One request before it is signed.
pub struct Call<'a> {
    pub method: &'a str,
    pub path: String,
    pub query: Vec<(&'a str, &'a str)>,
    pub body: Vec<u8>,
    pub content_type: &'a str,
}

impl<'a> Call<'a> {
    /// A call of the admin API: `path` is below `/api/v1`.
    pub fn admin(method: &'a str, path: &str) -> Call<'a> {
        let path = format!("/api/v1{path}");
        Call {
            method,
            path,
            query: Vec::new(),
            body: Vec::new(),
            content_type: "application/json",
        }
    }

    pub fn query(mut self, key: &'a str, value: &'a str) -> Call<'a> {
        self.query.push((key, value));
        self
    }

    pub fn body(mut self, body: impl Into<Vec<u8>>) -> Call<'a> {
        self.body = body.into();
        self
    }

    pub fn json(self, value: &Value) -> Call<'a> {
        let bytes = serde_json::to_vec(value).expect("JSON");
        self.body(bytes)
    }

    fn uri(&self) -> String {
        let pair = |(key, value): &(&str, &str)| format!("{key}={}", utf8_percent_encode(value, QUERY));
        let query = self.query.iter().map(pair).collect::<Vec<_>>().join("&");
        if query.is_empty() {
            self.path.clone()
        } else {
            format!("{}?{query}", self.path)
        }
    }

    /// The request signed with the keys for the service (`s3` for the admin API, `sts`).
    pub fn signed(&self, keys: &Keys, service: &str) -> http::Request<Body> {
        let hash = hex::encode(Sha256::digest(&self.body));
        let owned = |(key, value): &(&str, &str)| (key.to_string(), value.to_string());
        let mut sign = SignRequest {
            method: self.method.to_string(),
            host: HOST.to_string(),
            path: self.path.clone(),
            query: self.query.iter().map(owned).collect(),
            headers: vec![("X-Amz-Content-Sha256".to_string(), hash.clone())],
        };
        let params = SignParams::new(&keys.access, &keys.secret, &keys.token, "us-east-1");
        sign_v4_with(&mut sign, &params, service, &hash, Timestamp::now());
        let mut request = self.unsigned();
        for (name, value) in &sign.headers {
            let name = http::HeaderName::from_bytes(name.as_bytes()).expect("header name");
            request.headers_mut().insert(name, value.parse().expect("header value"));
        }
        request
    }

    pub fn unsigned(&self) -> http::Request<Body> {
        let builder = http::Request::builder()
            .method(self.method)
            .uri(self.uri())
            .header("host", HOST);
        let builder = builder
            .header("content-type", self.content_type)
            .header("content-length", self.body.len());
        builder.body(Body::from(self.body.clone())).expect("request")
    }
}

/// The reply of a router to a request.
pub async fn reply_of(router: axum::Router, request: http::Request<Body>) -> Reply {
    let response = router.oneshot(request).await.expect("a router never fails");
    let status = response.status().as_u16();
    let body = axum::body::to_bytes(response.into_body(), 64 << 20)
        .await
        .expect("body")
        .to_vec();
    Reply { status, body }
}

/// A running server with its admin surface.
pub struct Admin {
    pub server: TestServer,
}

impl Admin {
    pub async fn start(tag: &str) -> Admin {
        Admin {
            server: TestServer::start(tag).await,
        }
    }

    /// A server with two pools, on which decommission and rebalance are served.
    pub async fn start_pools(tag: &str) -> Admin {
        Admin {
            server: TestServer::start_pools(tag, 2).await,
        }
    }

    /// A user whose policy reaches no bucket of the tests. The IAM answers a user without any policy with a refusal,
    /// even for what concerns only itself.
    pub async fn add_plain_user(&self, name: &str, secret: &str) {
        let statement =
            json!({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::elsewhere/*"]});
        let policy = json!({"Version": "2012-10-17", "Statement": [statement]}).to_string();
        self.server.add_user(name, secret, Some(&policy)).await;
    }

    pub fn app(&self) -> &'static AppState {
        self.server.app
    }

    pub async fn send_as(&self, keys: &Keys, call: Call<'_>) -> Reply {
        reply_of(admin_routes(self.app()), call.signed(keys, "s3")).await
    }

    /// The call signed with the root keys.
    pub async fn send(&self, call: Call<'_>) -> Reply {
        self.send_as(&Keys::root(), call).await
    }

    pub async fn get(&self, path: &str) -> Reply {
        self.send(Call::admin("GET", path)).await
    }

    /// A server whose configuration has the lines before its identity providers initialize.
    pub async fn start_configured(tag: &str, config_lines: &[String]) -> Admin {
        Admin {
            server: TestServer::start_with_config(tag, config_lines).await,
        }
    }

    /// An unsigned STS call with the parameters in the form body.
    pub async fn sts(&self, form: &str) -> Reply {
        let mut call = Call::admin("POST", "").body(form);
        call.path = "/".to_string();
        call.content_type = "application/x-www-form-urlencoded";
        reply_of(sts_routes(self.app()).0, call.unsigned()).await
    }

    /// Temporary keys of the user by STS AssumeRole.
    pub async fn assume_role(&self, keys: &Keys) -> Keys {
        let form = b"Action=AssumeRole&Version=2011-06-15&DurationSeconds=3600".to_vec();
        let mut call = Call::admin("POST", "").body(form);
        call.path = "/".to_string();
        call.content_type = "application/x-www-form-urlencoded";
        keys_of_login(
            &reply_of(sts_routes(self.app()).0, call.signed(keys, "sts"))
                .await
                .done(),
        )
    }
}

/// The content of the first XML element of the name.
pub fn element(text: &str, name: &str) -> String {
    let rest = text
        .split(&format!("<{name}>"))
        .nth(1)
        .unwrap_or_else(|| panic!("{name} in {text}"));
    rest.split('<').next().unwrap_or_default().to_string()
}

/// The temporary credentials of an STS answer.
pub fn keys_of_login(reply: &Reply) -> Keys {
    let text = reply.text();
    let access = element(&text, "AccessKeyId");
    Keys {
        access,
        secret: element(&text, "SecretAccessKey"),
        token: element(&text, "SessionToken"),
    }
}
