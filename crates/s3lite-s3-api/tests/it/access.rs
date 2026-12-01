//! Who may do what: IAM users with canned policies, disabled accounts, regions of the signature and the owner rules.
use super::{gateway, run, Gateway, Req, Setup};
use s3lite_services::admin_types::{AccountStatus, AddOrUpdateUserReq, ACCOUNT_DISABLED, ACCOUNT_ENABLED};
use s3lite_ctx::Ctx;
use s3lite_ports::ports::iam::MappedPolicyKey;
use http::StatusCode;

/// An IAM user with a canned policy (`readonly`, `readwrite`, `writeonly`, `diagnostics`, ...); the secret is `<name>-secret-key`.
pub(super) async fn user(gw: &Gateway, name: &str, policy: &str, status: AccountStatus) -> (String, String) {
    let iam = gw.state.iam.iam_sys.read().clone().expect("iam");
    let secret = format!("{name}-secret-key");
    let request = AddOrUpdateUserReq { secret_key: secret.clone(), policy: String::new(), status };
    iam.create_user(&Ctx::background(), name, request).await.expect("create user");
    if !policy.is_empty() {
        let key = MappedPolicyKey { name, user_type: 0, is_group: false };
        iam.policy_db_set(&Ctx::background(), key, policy).await.expect("attach policy");
    }
    (name.to_string(), secret)
}

/// An IAM user whose only policy is the given document (the secret is `<name>-secret-key`).
pub(super) async fn user_with_document(gw: &Gateway, name: &str, document: &str) -> (String, String) {
    let iam = gw.state.iam.iam_sys.read().clone().expect("iam");
    let policy_name = format!("{name}-policy");
    let parsed = s3lite_services::pkg::policy::parse_config(document.as_bytes()).expect("a policy document");
    iam.set_policy(&Ctx::background(), &policy_name, parsed).await.expect("policy");
    user(gw, name, &policy_name, ACCOUNT_ENABLED).await
}

#[test]
fn a_readonly_user_reads_but_cannot_write() {
    run(async {
        let gw = gateway().await;
        let name = gw.bucket_name("acc");
        assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
        assert_eq!(Req::put(&format!("{name}/o")).body("data").send(gw).await.status, StatusCode::OK);
        let (access, secret) = user(gw, "reader1", "readonly", ACCOUNT_ENABLED).await;
        let read = Req::get(&format!("{name}/o")).user(&access, &secret).send(gw).await;
        assert_eq!(read.body.as_ref(), b"data", "{}", read.shown());
        let list = Req::get(&name).user(&access, &secret).send(gw).await;
        assert_eq!(list.status, StatusCode::FORBIDDEN, "readonly has no ListBucket: {}", list.shown());
        let write = Req::put(&format!("{name}/o2")).user(&access, &secret).body("x").send(gw).await;
        assert_eq!(write.error_code(), "AccessDenied", "{}", write.shown());
        let delete = Req::delete(&format!("{name}/o")).user(&access, &secret).send(gw).await;
        assert_eq!(delete.error_code(), "AccessDenied", "{}", delete.shown());
        let create = Req::put("not-allowed-bucket").user(&access, &secret).send(gw).await;
        assert_eq!(create.error_code(), "AccessDenied", "{}", create.shown());
        let tagging = Req::put(&format!("{name}/o")).query("tagging", "").user(&access, &secret).body("<Tagging><TagSet></TagSet></Tagging>").send(gw).await;
        assert_eq!(tagging.error_code(), "AccessDenied", "{}", tagging.shown());
        let policy = Req::get(&name).query("policy", "").user(&access, &secret).send(gw).await;
        assert_eq!(policy.error_code(), "AccessDenied", "{}", policy.shown());
        let buckets = Req::get("").user(&access, &secret).send(gw).await;
        assert_eq!(buckets.status, StatusCode::OK, "{}", buckets.shown());
    });
}

#[test]
fn a_user_without_a_policy_sees_no_buckets_and_a_writeonly_user_cannot_read() {
    run(async {
        let gw = gateway().await;
        let name = gw.bucket_name("acc2");
        assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
        let (nobody, nobody_secret) = user(gw, "nobody1", "", ACCOUNT_ENABLED).await;
        let listed = Req::get("").user(&nobody, &nobody_secret).send(gw).await;
        assert_eq!(listed.error_code(), "AccessDenied", "{}", listed.shown());
        let (writer, writer_secret) = user(gw, "writer1", "writeonly", ACCOUNT_ENABLED).await;
        let put = Req::put(&format!("{name}/w")).user(&writer, &writer_secret).body("x").send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let get = Req::get(&format!("{name}/w")).user(&writer, &writer_secret).send(gw).await;
        assert_eq!(get.error_code(), "AccessDenied", "{}", get.shown());
        let head = Req::head(&format!("{name}/w")).user(&writer, &writer_secret).send(gw).await;
        assert_eq!(head.status, StatusCode::FORBIDDEN);
        let absent = Req::get(&format!("{name}/absent")).user(&writer, &writer_secret).send(gw).await;
        assert_eq!(absent.error_code(), "AccessDenied", "{}", absent.shown());
    });
}

#[test]
fn a_disabled_account_and_an_unknown_one_are_told_apart() {
    run(async {
        let gw = gateway().await;
        let (access, secret) = user(gw, "off1", "readwrite", ACCOUNT_DISABLED).await;
        let off = Req::get("").user(&access, &secret).send(gw).await;
        assert_eq!(off.error_code(), "InvalidAccessKeyId", "{}", off.shown());
        let unknown = Req::get("").user("ghost-user", "ghost-secret-key").send(gw).await;
        assert_eq!(unknown.error_code(), "InvalidAccessKeyId", "{}", unknown.shown());
        let anonymous = Req::get("").anonymous().send(gw).await;
        assert_eq!(anonymous.error_code(), "AccessDenied", "{}", anonymous.shown());
    });
}

#[test]
fn the_signature_must_name_the_region_of_the_site() {
    run(async {
        let site = Gateway::start(Setup { region: "eu-west-1", ..Setup::bare() }).await;
        let name = site.bucket_name("region");
        let wrong = Req::put(&name).region("ap-south-1").send(&site).await;
        assert_eq!(wrong.error_code(), "AuthorizationHeaderMalformed", "{}", wrong.shown());
        let right = Req::put(&name).region("eu-west-1").send(&site).await;
        assert_eq!(right.status, StatusCode::OK, "{}", right.shown());
        let head = Req::head(&name).region("eu-west-1").send(&site).await;
        assert_eq!(head.header("x-amz-bucket-region"), "eu-west-1");
        let location = Req::get(&name).query("location", "").region("eu-west-1").send(&site).await;
        assert_eq!(location.element("LocationConstraint").as_deref(), Some("eu-west-1"), "{}", location.shown());
        let anywhere = Req::get("").send(&site).await;
        assert_eq!(anywhere.status, StatusCode::OK, "ListBuckets takes a signature of any region: {}", anywhere.text());
        let constrained = Req::put(&site.bucket_name("region2")).region("eu-west-1").body("<CreateBucketConfiguration><LocationConstraint>ap-south-1</LocationConstraint></CreateBucketConfiguration>").send(&site).await;
        assert_eq!(constrained.error_code(), "InvalidRegion", "{}", constrained.shown());
    });
}
