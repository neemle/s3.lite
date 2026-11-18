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
