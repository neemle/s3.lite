//! The LDAP login flows of the FTP and SFTP gateways against a `GatewayEnv` double with LDAP enabled . The double records what the gateways ask it to issue.
#[path = "it/s3stub.rs"]
mod s3stub;

use async_trait::async_trait;
use parking_lot::Mutex;
use russh::keys::ssh_key::{private::Ed25519Keypair, PrivateKey};
use s3lite_auth::auth;
use s3lite_gateway_ftp::cmd::{authenticateSSHConnection, NewFTPDriver};
use s3lite_gateway_ftp::env::{GatewayCtx, GatewayEnv};
use s3lite_gostd::vendor::ftp::{Addr, Context, Session};
use s3lite_gostd::vendor::ssh::{self, ConnMetadata, PublicKey};
use s3lite_ldap::pkg::ldap::DNSearchResult;
use s3stub::S3Stub;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

const CAROL_DN: &str = "uid=carol,ou=people,dc=example,dc=org";
const ISSUED_AK: &str = "ldap-issued-ak";

#[derive(Clone, Debug)]
struct Issued {
    claims: serde_json::Map<String, serde_json::Value>,
    parent: String,
    groups: Vec<String>,
}

struct Fixture {
    stub: S3Stub,
    issued: Mutex<Vec<Issued>>,
    ssh_key_line: String,
    gw: OnceLock<Arc<GatewayCtx>>,
}

impl Fixture {
    fn gw(&self) -> Arc<GatewayCtx> {
        self.gw.get().expect("fixture() builds the context").clone()
    }
}

struct LdapEnv(&'static Fixture);

fn dn_result(user: &str) -> DNSearchResult {
    let mut attrs: HashMap<String, Vec<String>> = HashMap::new();
    attrs.insert("mail".into(), vec![format!("{user}@example.org")]);
    attrs.insert("memberOf".into(), vec!["a".into(), "b".into()]); // multi-valued: not stored by the SFTP flow
    DNSearchResult { NormDN: format!("uid={user},ou=people,dc=example,dc=org"), ActualDN: format!("uid={user},ou=People,dc=example,dc=org"), Attributes: attrs }
}

#[async_trait]
impl GatewayEnv for LdapEnv {
    fn srv_port(&self) -> String {
        self.0.stub.port.to_string()
    }
    fn ldap_enabled(&self) -> bool {
        true
    }
    async fn service_account(&self, name: &str) -> anyhow::Result<Option<auth::Credentials>> {
        match name {
            "svc-acc" => Ok(Some(auth::Credentials { AccessKey: "svc-acc".into(), SecretKey: "svc-secret".into(), ..Default::default() })),
            "broken" => Err(anyhow::anyhow!("iam backend unavailable")),
            _ => Ok(None),
        }
    }
    fn ldap_bind(&self, user: &str, password: &str) -> anyhow::Result<(DNSearchResult, Vec<String>)> {
        match (user, password) {
            ("carol" | "dave", "ldap-pw") => Ok((dn_result(user), vec!["cn=staff,dc=example,dc=org".into()])),
            _ => Err(anyhow::anyhow!("LDAP Result Code 49 \"Invalid Credentials\"")),
        }
    }
    fn ldap_lookup(&self, user: &str) -> anyhow::Result<(DNSearchResult, Vec<String>)> {
        let mut r = dn_result(user);
        match user {
            "carol" => {
                r.Attributes.insert("sshPublicKey".into(), vec![self.0.ssh_key_line.clone()]);
            }
            "erin" => {
                r.Attributes.insert("sshPublicKey".into(), vec!["not a key".into()]);
            }
            "frank" => {} // no sshPublicKey attribute at all
            "dave" => {}
            _ => return Err(anyhow::anyhow!("user not found")),
        }
        Ok((r, vec![]))
    }
    async fn ldap_policy_count(&self, norm_dn: &str, _groups: &[String]) -> anyhow::Result<usize> {
        Ok(if norm_dn.contains("uid=dave,") { 0 } else { 2 })
    }
    fn ldap_expiry(&self) -> anyhow::Result<Duration> {
        Ok(Duration::from_secs(3600))
    }
    async fn issue_ldap_credentials(&self, claims: serde_json::Map<String, serde_json::Value>, parent: &str, groups: Vec<String>) -> anyhow::Result<auth::Credentials> {
        self.0.issued.lock().push(Issued { claims, parent: parent.to_string(), groups: groups.clone() });
        Ok(auth::Credentials { AccessKey: ISSUED_AK.into(), SecretKey: "ldap-issued-sk".into(), SessionToken: "ldap-issued-token".into(), ParentUser: parent.into(), Groups: groups, ..Default::default() })
    }
}

fn fixture() -> &'static Fixture {
    static F: OnceLock<&'static Fixture> = OnceLock::new();
    F.get_or_init(|| {
        let stub = S3Stub::start_on_thread();
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&[7u8; 32]));
        let ssh_key_line = key.public_key().to_openssh().expect("openssh");
        let f: &'static Fixture = Box::leak(Box::new(Fixture { stub, issued: Mutex::new(Vec::new()), ssh_key_line, gw: OnceLock::new() }));
        let _ = f.gw.set(GatewayCtx::new(Arc::new(LdapEnv(f))));
        f
    })
}

struct Conn(String);
impl ConnMetadata for Conn {
    fn User(&self) -> String { self.0.clone() }
    fn SessionID(&self) -> Vec<u8> { vec![] }
    fn ClientVersion(&self) -> Vec<u8> { vec![] }
    fn ServerVersion(&self) -> Vec<u8> { vec![] }
    fn RemoteAddr(&self) -> ssh::Addr { ssh::Addr::default() }
    fn LocalAddr(&self) -> ssh::Addr { ssh::Addr::default() }
}

fn client_key(f: &Fixture) -> Arc<dyn PublicKey> {
    ssh::ParseAuthorizedKey(f.ssh_key_line.as_bytes()).expect("parse").0
}

fn opt<'a>(p: &'a ssh::Permissions, k: &str) -> &'a str {
    p.CriticalOptions.get(k).map(String::as_str).unwrap_or("")
}

#[tokio::test]
async fn an_ldap_password_login_issues_temporary_credentials_with_the_looked_up_claims() {
    let f = fixture();
    let p = authenticateSSHConnection(&fixture().gw(), &Conn("carol".into()), None, Some(b"ldap-pw")).await.unwrap();
    assert_eq!(opt(&p, "AccessKey"), ISSUED_AK);
    assert_eq!(opt(&p, "SecretKey"), "ldap-issued-sk");
    assert_eq!(opt(&p, "SessionToken"), "ldap-issued-token");

    // other tests issue for carol too (key login: no groups, FTP: ldapActualUser): pick the password login of this flow
    let issued = f.issued.lock().iter().rev().find(|i| i.parent == CAROL_DN && !i.groups.is_empty() && !i.claims.contains_key("ldapActualUser")).cloned().expect("issued for carol");
    assert_eq!(issued.groups, ["cn=staff,dc=example,dc=org"]);
    assert_eq!(issued.claims["ldapUser"], CAROL_DN);
    assert_eq!(issued.claims["ldapUsername"], "carol");
    assert_eq!(issued.claims["ldapAttrib_mail"], "carol@example.org");
    assert!(!issued.claims.contains_key("ldapAttrib_memberOf"), "multi-valued attributes cannot be stored in the critical options");
    let exp = issued.claims["exp"].as_i64().expect("exp is a unix time");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    assert!((exp - now - 3600).abs() < 30, "exp = now + the LDAP expiry, got {}", exp - now);
}

#[tokio::test]
async fn a_service_account_password_wins_over_the_ldap_bind() {
    fixture();
    let ok = authenticateSSHConnection(&fixture().gw(), &Conn("svc-acc".into()), None, Some(b"svc-secret")).await.unwrap();
    assert_eq!((opt(&ok, "AccessKey"), opt(&ok, "SecretKey")), ("svc-acc", "svc-secret"));
    assert!(!ok.CriticalOptions.contains_key("SessionToken"));
    // a wrong service account secret is refused even though the LDAP password path exists
    let bad = authenticateSSHConnection(&fixture().gw(), &Conn("svc-acc=ldap".into()), None, Some(b"nope")).await.unwrap_err();
    assert_eq!(bad.to_string(), "Authentication failed, check your access credentials");
    // an IAM failure other than "no such service account" is not hidden behind an LDAP bind
    let broken = authenticateSSHConnection(&fixture().gw(), &Conn("broken=ldap".into()), None, Some(b"ldap-pw")).await.unwrap_err();
    assert_eq!(broken.to_string(), "iam backend unavailable");
}

#[tokio::test]
async fn a_failed_bind_falls_back_to_the_internal_user_store() {
    fixture();
    let e = authenticateSSHConnection(&fixture().gw(), &Conn("carol".into()), None, Some(b"wrong")).await.unwrap_err();
    assert!(e.to_string().to_lowercase().contains("no such user") || e.to_string().to_lowercase().contains("user"), "{e}");
    // with the explicit =ldap suffix there is no fallback: the bind error is returned
    let e = authenticateSSHConnection(&fixture().gw(), &Conn("carol=ldap".into()), None, Some(b"wrong")).await.unwrap_err();
    assert!(e.to_string().contains("Invalid Credentials"), "{e}");
}

#[tokio::test]
async fn a_user_without_policies_cannot_log_in() {
    fixture();
    let e = authenticateSSHConnection(&fixture().gw(), &Conn("dave=ldap".into()), None, Some(b"ldap-pw")).await.unwrap_err();
    assert_eq!(e.to_string(), "no policies present on this account");
}

#[tokio::test]
async fn a_public_key_must_match_the_ssh_public_key_attribute() {
    let f = fixture();
    let ok = authenticateSSHConnection(&fixture().gw(), &Conn("carol=ldap".into()), Some(client_key(f)), None).await.unwrap();
    assert_eq!(opt(&ok, "AccessKey"), ISSUED_AK);

    struct Other;
    impl PublicKey for Other {
        fn Type(&self) -> String { "ssh-ed25519".into() }
        fn Marshal(&self) -> Vec<u8> { b"someone else".to_vec() }
    }
    let mismatch = authenticateSSHConnection(&fixture().gw(), &Conn("carol=ldap".into()), Some(Arc::new(Other)), None).await.unwrap_err();
    assert_eq!(mismatch.to_string(), "Authentication failed, check your access credentials");

    let missing = authenticateSSHConnection(&fixture().gw(), &Conn("frank=ldap".into()), Some(client_key(f)), None).await;
    assert!(missing.is_err(), "a user without the sshPublicKey attribute cannot use a key");
    let bad_attr = authenticateSSHConnection(&fixture().gw(), &Conn("erin=ldap".into()), Some(client_key(f)), None).await.unwrap_err();
    assert_eq!(bad_attr.to_string(), "the public key provided could not be parsed");
}

#[tokio::test]
async fn neither_password_nor_key_is_a_refusal() {
    fixture();
    let e = authenticateSSHConnection(&fixture().gw(), &Conn("carol=ldap".into()), None, None).await.unwrap_err();
    assert_eq!(e.to_string(), "Authentication failed, check your access credentials");
}

fn ftp_ctx(user: &str) -> Context {
    Context { Sess: Arc::new(Session { id: "s".into(), remoteAddr: Addr("192.0.2.5:2121".into()), loginUser: user.into(), isLogin: true }), Cmd: "STAT".into(), Param: String::new(), Data: Default::default() }
}

#[tokio::test]
async fn ftp_check_passwd_follows_the_ldap_rules() {
    fixture();
    let d = NewFTPDriver(fixture().gw());
    let c = ftp_ctx("");
    assert!(d.CheckPasswd(&c, "carol", "ldap-pw").await.unwrap(), "bound and has policies");
    assert!(!d.CheckPasswd(&c, "dave", "ldap-pw").await.unwrap(), "bound but no policies");
    assert!(d.CheckPasswd(&c, "svc-acc", "svc-secret").await.unwrap());
    assert!(!d.CheckPasswd(&c, "svc-acc", "other").await.unwrap());
    assert!(d.CheckPasswd(&c, "carol", "bad").await.is_err(), "a failed bind is an error, not a plain refusal");
    assert!(d.CheckPasswd(&c, "broken", "x").await.is_err());
}

#[tokio::test]
async fn ftp_requests_of_an_ldap_user_are_signed_with_the_issued_credentials() {
    let f = fixture();
    f.stub.put("ldapb", "k", b"v");
    let d = NewFTPDriver(fixture().gw());
    d.Stat(&ftp_ctx("carol"), "/ldapb/k").await.unwrap();
    let seen = f.stub.requests_for("ldapb");
    assert!(!seen.is_empty());
    for s in &seen {
        assert_eq!(s.access_key, ISSUED_AK, "{s:?}");
        assert_eq!(s.session_token, "ldap-issued-token", "{s:?}");
    }
    let issued = f.issued.lock().iter().rev().find(|i| i.claims.get("ldapUsername").map(|v| v == "carol").unwrap_or(false) && i.claims.contains_key("ldapActualUser")).cloned().expect("issued by the FTP flow");
    assert_eq!(issued.claims["ldapActualUser"], "uid=carol,ou=People,dc=example,dc=org");
    assert_eq!(issued.claims["ldapAttrib_memberOf"], serde_json::json!(["a", "b"]), "the FTP flow keeps multi-valued attributes");

    let svc = d.Stat(&ftp_ctx("svc-acc"), "/ldapb/k").await;
    assert!(svc.is_ok());
    assert_eq!(f.stub.requests_for("ldapb").last().map(|s| s.access_key.clone()).as_deref(), Some("svc-acc"));

    let nopolicy = d.Stat(&ftp_ctx("dave"), "/ldapb/k").await.err().expect("dave has no policies");
    assert_eq!(nopolicy.to_string(), "Authentication failed, check your access credentials");
}
