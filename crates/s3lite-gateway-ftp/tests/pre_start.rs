//! Behaviour of a gateway that is not attached to a server (`DetachedEnv`, library use): safe defaults, every login
//! refused. The environment is constructor-injected, so two contexts with different environments coexist.
use async_trait::async_trait;
use s3lite_gateway_ftp::cmd::{authenticateSSHConnection, NewFTPDriver};
use s3lite_gateway_ftp::env::{authentication_failed, GatewayCtx, GatewayEnv};
use s3lite_gostd::vendor::ftp::{Addr, Context, Session};
use s3lite_gostd::vendor::ssh::{self, ConnMetadata};
use std::sync::Arc;

struct Conn;
impl ConnMetadata for Conn {
    fn User(&self) -> String { "alice".into() }
    fn SessionID(&self) -> Vec<u8> { vec![] }
    fn ClientVersion(&self) -> Vec<u8> { vec![] }
    fn ServerVersion(&self) -> Vec<u8> { vec![] }
    fn RemoteAddr(&self) -> ssh::Addr { ssh::Addr::default() }
    fn LocalAddr(&self) -> ssh::Addr { ssh::Addr::default() }
}

struct Other;
#[async_trait]
impl GatewayEnv for Other {
    fn srv_port(&self) -> String {
        "9999".to_string()
    }
}

#[tokio::test]
async fn defaults_refuse_every_login_and_contexts_do_not_share_an_environment() {
    let gw = GatewayCtx::detached();
    let e = gw.env();
    assert_eq!(e.srv_port(), "9000");
    assert!(!e.is_tls());
    assert_eq!(e.region(), "");
    assert_eq!(e.local_node_name(), "");
    assert!(!e.debug_log());
    assert_eq!(e.tls_key_files(), (String::new(), String::new()));
    assert!(!e.ldap_enabled());
    assert!(e.user("alice").await.is_none());
    assert!(e.service_account("alice").await.unwrap().is_none());
    assert!(e.ldap_bind("alice", "x").is_err());
    assert!(e.ldap_lookup("alice").is_err());
    assert_eq!(e.ldap_policy_count("dn", &[]).await.unwrap(), 0);
    assert!(e.ldap_expiry().is_err());
    assert!(e.issue_ldap_credentials(Default::default(), "p", vec![]).await.is_err(), "nothing is issued without an IAM system");
    e.publish_trace(Default::default()); // the detached trace sink drops entries

    // the gateways built on the defaults refuse everybody instead of panicking
    let ctx = Context { Sess: Arc::new(Session { id: "s".into(), remoteAddr: Addr("192.0.2.1:1".into()), loginUser: "alice".into(), isLogin: true }), Cmd: "PASS".into(), Param: String::new(), Data: Default::default() };
    let d = NewFTPDriver(gw.clone());
    assert!(!d.CheckPasswd(&ctx, "alice", "secret").await.unwrap());
    let stat = d.Stat(&ctx, "/bucket/key").await.err().expect("no client without a user");
    assert!(stat.to_string().to_lowercase().contains("user"), "{stat}");
    let ssh = authenticateSSHConnection(&gw, &Conn, None, Some(b"secret")).await.unwrap_err();
    assert!(ssh.to_string().to_lowercase().contains("user"), "{ssh}");

    let other = GatewayCtx::new(Arc::new(Other));
    assert_eq!(other.env().srv_port(), "9999");
    assert_eq!(gw.env().srv_port(), "9000", "another context does not change this one");
    assert_eq!(authentication_failed().to_string(), "Authentication failed, check your access credentials");
}
