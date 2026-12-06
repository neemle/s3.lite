//! The edges of the KMS API: a server without a KMS, callers without the KMS actions, keys that a policy names, and a KMS that
//! makes, decrypts and lists keys the way the status probe checks them.
use super::server::TestServer;
use crate::admin_types;
use crate::internal::kms;
use std::collections::HashMap;
use std::sync::Arc;

/// How the KMS under test answers a key probe.
#[derive(Clone, Copy)]
enum Probe {
    Healthy,
    CannotDecrypt,
    WrongKey,
    /// The KMS does not answer its status, its version and its keys.
    Down,
}

struct Kes {
    probe: Probe,
}

impl Kes {
    fn answers(&self) -> anyhow::Result<()> {
        if matches!(self.probe, Probe::Down) { Err(anyhow::anyhow!("the KMS is down")) } else { Ok(()) }
    }
}

#[async_trait::async_trait]
impl kms::Conn for Kes {
    async fn version(&self) -> anyhow::Result<String> {
        self.answers().map(|()| "kes-test".to_string())
    }

    async fn ap_is(&self) -> anyhow::Result<Vec<admin_types::KMSAPI>> {
        Ok(vec![admin_types::KMSAPI { method: "GET".to_string(), path: "/version".to_string(), ..Default::default() }])
    }

    async fn status(&self) -> anyhow::Result<HashMap<String, admin_types::ItemState>> {
        self.answers()?;
        Ok(HashMap::from([("kes.test:7373".to_string(), admin_types::ITEM_ONLINE)]))
    }

    async fn create_key(&self, _request: &kms::CreateKeyRequest) -> anyhow::Result<()> {
        Ok(())
    }

    async fn list_keys(&self, _request: &kms::ListRequest) -> anyhow::Result<(Vec<admin_types::KMSKeyInfo>, String)> {
        self.answers()?;
        let keys = ["alpha", "beta"].map(|name| admin_types::KMSKeyInfo { name: name.to_string(), ..Default::default() });
        Ok((keys.to_vec(), String::new()))
    }

    async fn generate_key(&self, request: &kms::GenerateKeyRequest) -> anyhow::Result<kms::DEK> {
        Ok(kms::DEK { key_id: request.name.clone(), version: 0, plaintext: vec![1; 32], ciphertext: vec![2; 32] })
    }

    async fn decrypt(&self, _request: &kms::DecryptRequest) -> anyhow::Result<Vec<u8>> {
        match self.probe {
            Probe::Healthy => Ok(vec![1; 32]),
            Probe::CannotDecrypt => Err(anyhow::anyhow!("the key cannot decrypt")),
            Probe::WrongKey => Ok(vec![9; 32]),
            Probe::Down => Err(anyhow::anyhow!("down")),
        }
    }

    async fn mac(&self, _request: &kms::MACRequest) -> anyhow::Result<Vec<u8>> {
        Ok(Vec::new())
    }
}

async fn server_with_kms(tag: &str, probe: Probe) -> TestServer {
    let server = TestServer::start(tag).await;
    let mut kms = *kms::new_builtin("alpha", &[7u8; 32]).expect("the built-in KMS");
    kms.conn = Box::new(Kes { probe });
    *server.app.cells.cfg.kms.write() = Some(Arc::new(kms));
    server
}

const CALLS: [(&str, &str); 7] = [
    ("GET", "/api/v1/kms/status"),
    ("GET", "/api/v1/kms/metrics"),
    ("GET", "/api/v1/kms/apis"),
    ("GET", "/api/v1/kms/version"),
    ("GET", "/api/v1/kms/keys"),
    ("POST", "/api/v1/kms/keys/alpha"),
    ("GET", "/api/v1/kms/keys/alpha/status"),
];

#[tokio::test(flavor = "multi_thread")]
async fn a_server_without_a_kms_answers_every_call_with_not_implemented() {
    let server = TestServer::start("kms-none").await;
    let mut seen = Vec::new();
    for (method, path) in CALLS {
        let reply = server.send(server.call(method, path)).await;
        seen.push((path, reply.status, reply.json()["error"].as_str().unwrap_or_default().contains("KMS is not configured")));
    }
    assert!(seen.iter().all(|(_, status, said)| *status == 501 && *said), "{seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_caller_without_the_kms_actions_is_denied_every_call() {
    let server = server_with_kms("kms-denied", Probe::Healthy).await;
    assert_eq!(server.put("/api/v1/users/nobody", r#"{"secretKey":"nobody-secret-12","status":"enabled"}"#).await.status, 200);
    let mut seen = Vec::new();
    for (method, path) in CALLS {
        let reply = server.send(server.call(method, path).as_user("nobody", "nobody-secret-12")).await;
        seen.push((path, reply.status));
    }
    assert!(seen.iter().all(|(_, status)| *status == 403), "{seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kms_that_lists_and_creates_keys_is_asked_for_them() {
    let server = server_with_kms("kms-keys-listed", Probe::Healthy).await;
    let apis = server.get("/api/v1/kms/apis").await;
    assert_eq!((apis.status, apis.json()[0]["Path"].as_str()), (200, Some("/version")), "{}", apis.text());
    let created = server.post("/api/v1/kms/keys/gamma", "").await;
    assert_eq!(created.status, 200, "{}", created.text());
    let keys = server.get("/api/v1/kms/keys").await.json();
    assert_eq!(keys.as_array().map(|list| list.iter().map(|key| key["name"].as_str().unwrap_or_default().to_string()).collect::<Vec<_>>()), Some(vec!["alpha".to_string(), "beta".to_string()]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_policy_decides_per_key_name_what_a_caller_creates_and_lists() {
    let server = server_with_kms("kms-key-names", Probe::Healthy).await;
    assert_eq!(server.put("/api/v1/users/keeper", r#"{"secretKey":"keeper-secret-12","status":"enabled"}"#).await.status, 200);
    let policy = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["kms:CreateKey","kms:ListKeys"],"Resource":["arn:s3lite:kms:::alpha","arn:s3lite:kms:::new-*"]}]}"#;
    assert_eq!(server.put("/api/v1/policies/keeper", policy).await.status, 200);
    assert_eq!(server.put("/api/v1/policy-mappings?policyName=keeper&userOrGroup=keeper&isGroup=false", "").await.status, 200);
    let as_keeper = |method: &'static str, path: &'static str| server.send(server.call(method, path).as_user("keeper", "keeper-secret-12"));
    assert_eq!(as_keeper("POST", "/api/v1/kms/keys/new-one").await.status, 200);
    assert_eq!(as_keeper("POST", "/api/v1/kms/keys/other").await.status, 403, "a key name outside the resources of the policy");
    let listed = as_keeper("GET", "/api/v1/kms/keys").await;
    assert_eq!(listed.status, 200, "{}", listed.text());
    let names: Vec<String> = listed.json().as_array().unwrap().iter().map(|key| key["name"].as_str().unwrap_or_default().to_string()).collect();
    assert_eq!(names, ["alpha"], "only the keys the policy names are listed");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_key_probe_reports_a_key_that_cannot_decrypt_or_decrypts_to_another_key() {
    let healthy = server_with_kms("kms-probe-healthy", Probe::Healthy).await;
    let status = healthy.get("/api/v1/kms/keys/alpha/status").await.json();
    assert_eq!(status, serde_json::json!({"key-id": "alpha"}), "a key that works reports no error");
    let broken = server_with_kms("kms-probe-broken", Probe::CannotDecrypt).await;
    let status = broken.get("/api/v1/kms/keys/alpha/status").await.json();
    assert_eq!(status["decryption-error"], "the key cannot decrypt", "{status}");
    let wrong = server_with_kms("kms-probe-wrong", Probe::WrongKey).await;
    let status = wrong.get("/api/v1/kms/keys/alpha/status").await.json();
    assert_eq!(status["decryption-error"], "The generated and the decrypted data key do not match", "{status}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kms_that_is_down_answers_its_calls_with_the_error() {
    let server = server_with_kms("kms-down", Probe::Down).await;
    let mut seen = Vec::new();
    for path in ["/api/v1/kms/status", "/api/v1/kms/version", "/api/v1/kms/keys"] {
        let reply = server.get(path).await;
        seen.push((path, reply.status, reply.text().contains("down")));
    }
    assert!(seen.iter().all(|(_, status, said)| *status == 500 && *said), "{seen:?}");
}
