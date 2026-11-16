//! SSH authentication of the SFTP gateway against the identity store of the environment (built-in users only: LDAP is
//! off in this binary, see `tests/ldap_login.rs` for the LDAP flows).
use crate::fixture::*;
use s3lite_gateway_ftp::cmd::{authenticateSSHConnection, sshPasswordAuth, sshPubKeyAuth, supportedKexAlgos, preferredKexAlgos, supportedCiphers, preferredCiphers, supportedMACs, supportedPubKeyAuthAlgos};
use s3lite_gostd::vendor::ssh::{Addr, ConnMetadata, PublicKey};
use std::sync::Arc;

struct Conn(String);

impl ConnMetadata for Conn {
    fn User(&self) -> String {
        self.0.clone()
    }
    fn SessionID(&self) -> Vec<u8> {
        b"sid".to_vec()
    }
    fn ClientVersion(&self) -> Vec<u8> {
        b"SSH-2.0-test".to_vec()
    }
    fn ServerVersion(&self) -> Vec<u8> {
        b"SSH-2.0-s3lite".to_vec()
    }
    fn RemoteAddr(&self) -> Addr {
        Addr::default()
    }
    fn LocalAddr(&self) -> Addr {
        Addr::default()
    }
}

struct PlainKey;

impl PublicKey for PlainKey {
    fn Type(&self) -> String {
        "ssh-ed25519".to_string()
    }
    fn Marshal(&self) -> Vec<u8> {
        b"plain-key".to_vec()
    }
}

#[tokio::test]
async fn a_built_in_user_logs_in_with_the_secret_and_gets_its_keys_as_critical_options() {
    fixture();
    let p = sshPasswordAuth(&fixture().gw(), &Conn(USER.into()), SECRET.as_bytes()).await.unwrap();
    assert_eq!(p.CriticalOptions.get("AccessKey").map(String::as_str), Some(USER));
    assert_eq!(p.CriticalOptions.get("SecretKey").map(String::as_str), Some(SECRET));
    assert!(!p.CriticalOptions.contains_key("SessionToken"), "a permanent user has no session token");
    assert!(p.Extensions.is_empty());
}

#[tokio::test]
async fn wrong_passwords_unknown_users_and_temporary_credentials_are_refused() {
    fixture();
    for bad in ["", "wrong", "alice-secre", "alice-secret!"] {
        let e = sshPasswordAuth(&fixture().gw(), &Conn(USER.into()), bad.as_bytes()).await.unwrap_err();
        assert_eq!(e.to_string(), "Authentication failed, check your access credentials", "password {bad:?}");
    }
    let nobody = sshPasswordAuth(&fixture().gw(), &Conn("nobody".into()), b"x").await.unwrap_err();
    assert!(nobody.to_string().to_lowercase().contains("user"), "{nobody}");
    let temp = sshPasswordAuth(&fixture().gw(), &Conn(TEMP_USER.into()), b"tmp-secret").await.unwrap_err();
    assert_eq!(temp.to_string(), "Authentication failed, check your access credentials", "temporary credentials cannot log in over SFTP");
}

#[tokio::test]
async fn the_svc_suffix_selects_the_internal_user_and_ldap_suffix_needs_ldap() {
    fixture();
    let svc = authenticateSSHConnection(&fixture().gw(), &Conn(format!("{USER}=svc")), None, Some(SECRET.as_bytes())).await.unwrap();
    assert_eq!(svc.CriticalOptions.get("AccessKey").map(String::as_str), Some(USER));
    let ldap = authenticateSSHConnection(&fixture().gw(), &Conn(format!("{USER}=ldap")), None, Some(SECRET.as_bytes())).await.unwrap_err();
    assert_eq!(ldap.to_string(), "ldap authentication is not enabled");
}

#[tokio::test]
async fn a_public_key_alone_never_logs_a_built_in_user_in() {
    fixture();
    // no trusted CA is configured in this binary: the key branch compares the (absent) password with the secret
    let key: Arc<dyn PublicKey> = Arc::new(PlainKey);
    let e = sshPubKeyAuth(&fixture().gw(), &Conn(USER.into()), key).await.unwrap_err();
    assert_eq!(e.to_string(), "Authentication failed, check your access credentials");
}

#[test]
fn the_algorithm_lists_keep_their_preference_order_and_the_preferred_ones_are_supported() {
    assert_eq!(supportedKexAlgos.first().map(String::as_str), Some("curve25519-sha256"));
    assert_eq!(supportedKexAlgos.last().map(String::as_str), Some("diffie-hellman-group1-sha1"));
    assert!(!preferredKexAlgos.iter().any(|a| a == "diffie-hellman-group1-sha1" || a == "diffie-hellman-group16-sha512"), "slow and weak kex are not preferred");
    for a in preferredKexAlgos.iter() {
        assert!(supportedKexAlgos.contains(a), "{a}");
    }
    for c in preferredCiphers.iter() {
        assert!(supportedCiphers.contains(c), "{c}");
    }
    assert!(supportedMACs.iter().all(|m| !m.contains("md5")), "md5 MACs are removed");
    assert_eq!(supportedPubKeyAuthAlgos.first().map(String::as_str), Some("ssh-ed25519"));
}
