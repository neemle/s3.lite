//! The first-start bootstrap on a running node: the default buckets and the extra access key the environment asks for.
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::BucketOptions;
use s3lite_services::first_start::server::{run_server_bootstrap, BootstrapEnv};
use s3lite_services::first_start::spec::{AccessKeySpec, BootstrapSpec, BucketSpec, Secret};
use s3lite_testkit::services_server::{TestServer, ROOT_ACCESS_KEY};

fn bucket(name: &str, versioning: bool, object_lock: bool) -> BucketSpec {
    BucketSpec { name: name.to_string(), versioning, object_lock }
}

fn spec() -> BootstrapSpec {
    BootstrapSpec {
        buckets: vec![bucket("photos", false, false), bucket("vault", true, true)],
        access_key: Some(AccessKeySpec { access_key: "appkey".to_string(), secret_key: Secret::new("appsecret1") }),
    }
}

async fn run(server: &TestServer, spec: &BootstrapSpec) -> anyhow::Result<()> {
    let iam = server.app.iam.iam_sys.read().clone().expect("iam");
    run_server_bootstrap(spec, server.objects(), iam, BootstrapEnv::of(server.app)).await
}

async fn flags_of(server: &TestServer, name: &str) -> (bool, bool) {
    let info = server.objects().get_bucket_info(&Ctx::background(), name, BucketOptions::default()).await.expect("bucket");
    (info.versioning, info.object_locking)
}

async fn stored_secret(server: &TestServer, access_key: &str) -> Option<(String, String)> {
    let iam = server.app.iam.iam_sys.read().clone().expect("iam");
    let (identity, found) = iam.check_key(&Ctx::background(), access_key).await.ok()?;
    found.then(|| (identity.credentials.parent_user, identity.credentials.secret_key))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_buckets_and_the_key_of_the_environment_are_created() {
    let server = TestServer::start("first-start").await;
    run(&server, &spec()).await.unwrap();
    assert_eq!(flags_of(&server, "photos").await, (false, false));
    assert_eq!(flags_of(&server, "vault").await, (true, true));
    assert_eq!(stored_secret(&server, "appkey").await, Some((ROOT_ACCESS_KEY.to_string(), "appsecret1".to_string())));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_start_changes_nothing() {
    let server = TestServer::start("first-start-twice").await;
    run(&server, &spec()).await.unwrap();
    let mut changed = spec();
    changed.buckets[0].versioning = true;
    changed.access_key = Some(AccessKeySpec { access_key: "appkey".to_string(), secret_key: Secret::new("rotated-secret") });
    run(&server, &changed).await.unwrap();
    assert_eq!(flags_of(&server, "photos").await, (false, false), "an existing bucket keeps its flags");
    assert_eq!(stored_secret(&server, "appkey").await.unwrap().1, "appsecret1", "an existing key keeps its secret");
    run(&server, &spec()).await.expect("a start with the same secret finds the key as it was");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_access_key_of_another_user_is_not_taken_over() {
    let server = TestServer::start("first-start-foreign").await;
    server.add_user("appkey", "alice-secret", None).await;
    let error = run(&server, &spec()).await.unwrap_err();
    assert!(error.to_string().contains("not a service account of the root user"), "{error:#}");
    assert_eq!(stored_secret(&server, "appkey").await.unwrap().1, "alice-secret");
}

#[tokio::test(flavor = "multi_thread")]
async fn bucket_federation_and_the_bootstrap_buckets_exclude_each_other() {
    let server = TestServer::start("first-start-federated").await;
    let iam = server.app.iam.iam_sys.read().clone().expect("iam");
    let env = BootstrapEnv { federated: true, root_access_key: ROOT_ACCESS_KEY.to_string(), notify: &server.app.notify.notification_sys };
    let error = run_server_bootstrap(&spec(), server.objects(), iam, env).await.unwrap_err();
    assert!(error.to_string().contains("federation"), "{error:#}");
    assert!(server.objects().get_bucket_info(&Ctx::background(), "photos", BucketOptions::default()).await.is_err(), "nothing was created");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_that_cannot_be_made_stops_the_bootstrap() {
    let server = TestServer::start("first-start-refused").await;
    let refused = BootstrapSpec { buckets: vec![bucket("ab", false, false)], access_key: None };
    let error = run(&server, &refused).await.unwrap_err();
    assert!(error.to_string().contains("cannot create default bucket"), "{error:#}");
}

mod ports {
    use async_trait::async_trait;
    use s3lite_services::first_start::apply::{apply, BootstrapPorts, BucketOutcome, KeyState};
    use s3lite_services::first_start::spec::{AccessKeySpec, BootstrapSpec, BucketSpec, Secret};
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Ports that answer as told: a key that exists with the secret, and a lookup or a creation that fails.
    #[derive(Default)]
    struct Told {
        lookup_fails: bool,
        create_fails: bool,
        key_exists: bool,
        unlocked: AtomicBool,
    }

    #[async_trait]
    impl BootstrapPorts for Told {
        async fn lock(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn unlock(&self) {
            self.unlocked.store(true, Ordering::SeqCst);
        }
        async fn make_bucket(&self, _: &BucketSpec) -> anyhow::Result<BucketOutcome> {
            Ok(BucketOutcome::Created)
        }
        async fn key_state(&self, _: &AccessKeySpec) -> anyhow::Result<KeyState> {
            match (self.lookup_fails, self.key_exists) {
                (true, _) => Err(anyhow::anyhow!("iam is away")),
                (false, true) => Ok(KeyState::Present { parent: "root".to_string(), secret_matches: true }),
                (false, false) => Ok(KeyState::Absent),
            }
        }
        async fn create_key(&self, _: &AccessKeySpec, _: &str) -> anyhow::Result<()> {
            if self.create_fails { Err(anyhow::anyhow!("iam is read only")) } else { Ok(()) }
        }
    }

    fn with_key() -> BootstrapSpec {
        BootstrapSpec { buckets: Vec::new(), access_key: Some(AccessKeySpec { access_key: "appkey".to_string(), secret_key: Secret::new("appsecret1") }) }
    }

    #[tokio::test]
    async fn a_key_that_cannot_be_looked_up_or_created_stops_the_bootstrap_and_frees_the_lock() {
        let lookup = Told { lookup_fails: true, ..Default::default() };
        let error = apply(&with_key(), "root", &lookup).await.expect_err("the lookup fails");
        assert!(error.to_string().contains("cannot look up access key") && error.to_string().contains("iam is away"), "{error:#}");
        assert!(lookup.unlocked.load(Ordering::SeqCst));
        let create = Told { create_fails: true, ..Default::default() };
        let error = apply(&with_key(), "root", &create).await.expect_err("the creation fails");
        assert!(error.to_string().contains("cannot create access key") && error.to_string().contains("iam is read only"), "{error:#}");
        assert!(create.unlocked.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn a_key_that_exists_is_left_as_it_is() {
        let report = apply(&with_key(), "root", &Told { key_exists: true, ..Default::default() }).await.unwrap();
        assert_eq!(report.len(), 1);
    }
}

mod environment {
    use s3lite_services::first_start::server::spec_from_env;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string())
    }

    #[test]
    fn the_variables_are_a_spec_nothing_or_an_error() {
        assert!(spec_from_env(&env(&[]), "root").unwrap().is_none(), "no variable, no bootstrap");
        let spec = spec_from_env(&env(&[("S3LITE_DEFAULT_BUCKETS", "photos")]), "root").unwrap().expect("a spec");
        assert_eq!(spec.buckets.len(), 1);
        let error = spec_from_env(&env(&[("S3LITE_DEFAULT_ACCESS_KEY", "appkey")]), "root").expect_err("a key without a secret");
        assert!(error.to_string().contains("S3LITE_DEFAULT_SECRET_KEY"), "{error:#}");
        let pairs = [("S3LITE_DEFAULT_ACCESS_KEY", "root"), ("S3LITE_DEFAULT_SECRET_KEY", "appsecret1")];
        let error = spec_from_env(&env(&pairs), "root").expect_err("the key of the root user");
        assert!(error.to_string().contains("must differ from the root access key"), "{error:#}");
    }
}
