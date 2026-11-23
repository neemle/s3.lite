use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use s3lite_services::cmd::{iam_system, site_replication_system};
use crate::cmd::tests::identity_world::{FORM, Who, lose_two_drives, plant_unreadable_document, start_with_users};
use crate::cmd::tests::server::{Reply, TestServer};
use s3lite_testkit::http_server::{HttpServer, Resp};
use s3lite_testkit::ldap_server::{standard_directory, tls};
use s3lite_testkit::ldap_server::standard_directory::{GROUPS, PEOPLE, SVC_DN, SVC_PW};
use s3lite_testkit::oidc_provider::Idp;
use serde_json::json;
use crate::cmd::tests::sts_login_failures::login_policy::{error_code, error_message};

async fn assume_role_as(server: &TestServer, who: &Who, form: String) -> Reply {
    server.send_sts(server.call("POST", "/").body(form).with_session_token(&who.access_key, &who.secret_key, &who.session_token).for_service("sts", FORM)).await
}

#[tokio::test(flavor = "multi_thread")]
async fn an_assume_role_call_is_refused_for_a_body_a_form_or_a_user_that_cannot_be_read() {
    let server = start_with_users("sts-assume-unusable").await;
    let (root, alice, bob) = (Who::root(), Who::user("alice"), Who::user("bob"));
    let too_large = assume_role_as(&server, &root, "x".repeat((10 << 20) + 1)).await;
    assert_eq!((too_large.status, error_code(&too_large).as_str()), (400, "InvalidParameterValue"), "{}", error_message(&too_large));
    let malformed = assume_role_as(&server, &root, "Action=AssumeRole&Version=2011-06-15&bad=%zz".to_string()).await;
    assert_eq!((malformed.status, error_code(&malformed).as_str()), (400, "InvalidParameterValue"), "{}", malformed.text());
    let form = "Action=AssumeRole&Version=2011-06-15".to_string();
    plant_unreadable_document(&server, "policydb/users/bob.json");
    let unreadable_mapping = assume_role_as(&server, &bob, form.clone()).await;
    assert_eq!((unreadable_mapping.status, error_code(&unreadable_mapping).as_str()), (400, "InvalidParameterValue"), "{}", unreadable_mapping.text());
    plant_unreadable_document(&server, "users/alice/identity.json");
    let unreadable_revision = assume_role_as(&server, &alice, form).await;
    assert_eq!((unreadable_revision.status, error_code(&unreadable_revision).as_str()), (500, "InternalError"), "{}", unreadable_revision.text());
}
