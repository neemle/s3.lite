//! The credentials endpoint of a container and the web identity of a cluster.
use crate::process::{ask, json, proxied};
use s3lite_testkit::scripted_http::{Fake, Resp};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// A new directory of one test, removed with what is in it when the value drops.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).expect("the time");
        let name = format!("s3client-iam-{tag}-{}-{}", std::process::id(), now.as_nanos());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path).expect("a new directory");
        Scratch(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const FULL_URI: &str = "AWS_CONTAINER_CREDENTIALS_FULL_URI";

fn full_uri(fake: &Fake) -> Vec<(&'static str, String)> {
    vec![(FULL_URI, format!("http://{}/creds", fake.host()))]
}

async fn answer(reply: Resp) -> String {
    let fake = Fake::start(move |_| reply.clone()).await;
    ask("", full_uri(&fake)).await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_endpoint_of_the_container_is_asked_with_its_token() {
    let body =
        r#"{"AccessKeyId":"key","SecretAccessKey":"secret","Token":"session","Expiration":"2999-01-01T00:00:00Z"}"#;
    let fake = Fake::start(move |_| json(body)).await;
    let mut environment = full_uri(&fake);
    environment.push(("AWS_CONTAINER_AUTHORIZATION_TOKEN", "pass".into()));
    assert_eq!(ask("", environment).await, "GOT with-session expired=false");
    assert_eq!(fake.last().header("authorization"), Some("pass"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_token_of_the_container_is_read_from_its_file() {
    let scratch = Scratch::new("token");
    let file = scratch.file("token");
    std::fs::write(&file, "from-file\n").expect("the token file");
    let body = r#"{"Code":"Success","AccessKeyId":"key","SecretAccessKey":"secret","SessionToken":"other"}"#;
    let fake = Fake::start(move |_| json(body)).await;
    let mut environment = full_uri(&fake);
    environment.push(("AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE", file.display().to_string()));
    assert_eq!(ask("", environment).await, "GOT with-other-session expired=false");
    assert_eq!(fake.last().header("authorization"), Some("from-file"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_of_the_endpoint_is_reported() {
    let failed = answer(json(r#"{"Code":"Failed","Message":"no role"}"#)).await;
    assert_eq!(failed, "REFUSED Failed: no role");
    let document = answer(Resp::error(403, "AccessDenied", "not for you")).await;
    assert_eq!(document, "REFUSED not for you");
    let plain = answer(Resp::new(500).body(b"broken")).await;
    assert_eq!(plain, "REFUSED broken");
    let no_json = answer(json("<")).await;
    assert!(no_json.contains("expected value"), "{no_json}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_relative_uri_names_the_address_of_the_container_host() {
    let fake = Fake::start(|_| json(r#"{"AccessKeyId":"key","SecretAccessKey":"secret"}"#)).await;
    let mut environment = proxied(&fake);
    environment.push(("AWS_CONTAINER_CREDENTIALS_RELATIVE_URI", "/v2/credentials".into()));
    assert_eq!(ask("", environment).await, "GOT without-session expired=false");
    assert_eq!(fake.last().target, "http://169.254.170.2/v2/credentials");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_web_identity_needs_its_token_file_and_a_usable_region() {
    let scratch = Scratch::new("identity");
    let file = scratch.file("identity");
    let environment = vec![("S3LITE_TEST_IAM_TOKEN_FILE", file.display().to_string())];
    let missing = ask("arn:role", environment.clone()).await;
    assert!(missing.contains("No such file"), "{missing}");
    std::fs::write(&file, "identity").expect("the token file");
    for region in ["no region", "cn-no region"] {
        // a region with a space makes no URL, so nothing is sent
        let mut environment = environment.clone();
        environment.push(("AWS_REGION", region.to_string()));
        let refused = ask("arn:role", environment).await;
        assert!(refused.contains("invalid"), "{region}: {refused}");
    }
}
