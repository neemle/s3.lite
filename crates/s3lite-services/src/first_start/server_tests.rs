//! The server-facing half of the first-start bootstrap: the variables it reads, the federation it refuses and the report it logs.
use super::*;
use std::collections::HashMap;

fn env_of(pairs: &[(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<&str, &str> = pairs.iter().copied().collect();
    move |name| map.get(name).map(|value| (*value).to_string())
}

#[test]
fn no_bootstrap_variable_means_no_bootstrap_and_the_variables_make_a_spec() {
    assert!(spec_from_env(&env_of(&[]), "root").unwrap().is_none());
    let spec = spec_from_env(&env_of(&[("S3LITE_DEFAULT_BUCKETS", "photos:versioning")]), "root").unwrap().expect("a spec");
    assert_eq!(spec.buckets.len(), 1);
    assert!(spec.buckets[0].versioning && spec.access_key.is_none());
}

#[test]
fn an_invalid_variable_and_a_key_that_is_the_root_key_are_refused() {
    let error = spec_from_env(&env_of(&[("S3LITE_DEFAULT_BUCKETS", "Bad_Name!")]), "root").unwrap_err().to_string();
    assert!(error.contains("S3LITE_DEFAULT_BUCKETS"), "{error}");
    let root = spec_from_env(&env_of(&[("S3LITE_DEFAULT_ACCESS_KEY", "rootkey1"), ("S3LITE_DEFAULT_SECRET_KEY", "a-secret-key")]), "rootkey1").unwrap_err().to_string();
    assert!(!root.contains("a-secret-key"), "a secret is never part of a message: {root}");
}

#[test]
fn the_process_environment_without_the_variables_asks_for_nothing() {
    assert!(spec_from_process_env("root").unwrap().is_none());
    assert!(process_env("S3LITE_NO_SUCH_BOOTSTRAP_VARIABLE").is_none());
}

#[test]
fn a_bootstrap_of_buckets_is_refused_on_a_federated_deployment() {
    let env = |federated| BootstrapEnv { federated, root_access_key: "root".to_string(), notify: &*Box::leak(Box::new(Svc::new())) };
    assert!(refuse_federation(&env(false)).is_ok());
    let error = refuse_federation(&env(true)).unwrap_err().to_string();
    assert!(error.contains("cannot be combined with bucket federation"), "{error}");
}

struct Scripted;

#[async_trait]
impl BootstrapPorts for Scripted {
    async fn lock(&self) -> Result<()> {
        Ok(())
    }
    async fn unlock(&self) {}
    async fn make_bucket(&self, bucket: &BucketSpec) -> Result<BucketOutcome> {
        Ok(if bucket.name == "old" { BucketOutcome::AlreadyExists } else { BucketOutcome::Created })
    }
    async fn key_state(&self, _key: &AccessKeySpec) -> Result<KeyState> {
        Ok(KeyState::Present { parent: "root".to_string(), secret_matches: false })
    }
    async fn create_key(&self, _key: &AccessKeySpec, _parent: &str) -> Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn every_kind_of_item_of_the_report_is_logged_and_a_failure_of_the_apply_is_returned() {
    let spec = BootstrapSpec {
        buckets: vec![BucketSpec { name: "new".to_string(), versioning: false, object_lock: false }, BucketSpec { name: "old".to_string(), versioning: false, object_lock: false }],
        access_key: Some(AccessKeySpec { access_key: "bootkey".to_string(), secret_key: crate::first_start::spec::Secret::new("bootsecret") }),
    };
    apply_and_log(&spec, "root", &Scripted).await.unwrap();
    log_item(&ReportItem::KeyCreated("k".to_string()));
    log_item(&ReportItem::KeyExists("k".to_string()));
    let foreign = BootstrapSpec { buckets: Vec::new(), access_key: spec.access_key.clone() };
    assert!(apply_and_log(&foreign, "someone-else", &Scripted).await.is_err(), "a key of another owner stops the bootstrap");
}

#[test]
fn the_environment_of_the_bootstrap_is_read_from_the_process_state() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let env = BootstrapEnv::of(app);
    assert!(!env.federated);
    assert_eq!(env.root_access_key, app.iam.active_cred.read().access_key);
}
