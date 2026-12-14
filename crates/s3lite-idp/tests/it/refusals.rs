//! Refusals that the other suites do not reach: a directory that fails the user search itself and a Keycloak realm
//! that would change the path of the admin URL.
use crate::common::{cfg, clean, client};
use crate::fake::Server;
use crate::idp::Idp;
use crate::ldap::lookup;
use crate::testdir;
use crate::testdir::{ALICE, PEOPLE};
use s3lite_idp::internal::config::identity::openid;

#[test]
fn a_failing_user_search_is_an_error_and_not_an_unknown_user() {
    let _e = clean();
    let server = Server::dir(testdir::standard().fail_search(PEOPLE, 2, 80));
    let config = lookup(&server);
    let Err(by_name) = config.get_validated_dn_for_username("alice") else {
        panic!("the search failed");
    };
    assert!(by_name.to_string().starts_with("Unable to find user DN: "), "{by_name}");
    let Err(with_groups) = config.get_validated_dn_with_groups("alice") else {
        panic!("the search failed");
    };
    assert!(with_groups.to_string().starts_with("Unable to find user DN: "), "{with_groups}");
}

#[test]
fn a_user_dn_is_validated_on_a_connection_the_caller_holds() {
    let _e = clean();
    let server = Server::dir(testdir::standard());
    let config = lookup(&server);
    let mut connection = config.ldap.open_connection().unwrap();
    config.ldap.lookup_bind(&mut connection).unwrap();
    let (found, under_base) = config.get_validated_user_dn(&mut connection, ALICE).unwrap();
    assert!(under_base && found.is_some());
}

#[tokio::test]
async fn a_keycloak_realm_that_is_a_dot_segment_is_refused() {
    let _e = clean();
    let idp = Idp::start();
    let line = format!(
        "identity_openid config_url={} client_id=cid client_secret=sec role_policy=rw vendor=keycloak \
         keycloak_admin_url={}/admin keycloak_realm=..",
        idp.config_url(),
        idp.srv.base()
    );
    let mut configuration = cfg(&[&line]);
    let looked_up = openid::lookup_config(&mut configuration, Some(client()), None, "us-east-1").await;
    let Err(error) = looked_up else {
        panic!("the realm is refused");
    };
    assert!(error.to_string().contains("Invalid Keycloak realm"), "{error}");
    assert!(idp.srv.requests_to("/token").is_empty(), "nothing is sent to the provider");
}
