//! LDAP identity (`identity::ldap`): configuration lookup from KVS and environment, binds, DN validation, group
//! lookups and expiry rules, against the fake LDAP server of `s3lite-ldap`'s tests (shared through `#[path]`).
use crate::common::{cfg, clean, env_with};
use crate::fake::{Dir, Server};
use crate::testdir::{self, ALICE, BOB, GROUPS, PEOPLE, SVC_DN, SVC_PW};
use s3lite_config::internal::config;
use s3lite_idp::internal::config::identity::ldap::{self, IsAuthError};
use std::collections::HashMap;
use std::time::Duration;

const GROUP_FILTER: &str = "(&(objectClass=groupOfNames)(member=%d))";

fn lines(addr: &str) -> String {
    format!(
        "identity_ldap server_addr={addr} server_insecure=on lookup_bind_dn=\"{SVC_DN}\" lookup_bind_password={SVC_PW} \
         user_dn_search_base_dn=\"{PEOPLE}\" user_dn_search_filter=\"(uid=%s)\" user_dn_attributes=\"cn, mail\" \
         group_search_base_dn=\"{GROUPS}\" group_search_filter=\"{GROUP_FILTER}\""
    )
}

fn lookup(srv: &Server) -> ldap::Config {
    let mut c = cfg(&[&lines(&srv.addr())]);
    let (l, err) = ldap::Lookup(&mut c, None);
    assert!(err.is_none(), "{err:?}");
    l
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

#[test]
fn lookup_builds_an_enabled_configuration_from_the_stored_values() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let l = lookup(&srv);
    assert!(l.Enabled());
    assert_eq!(l.LDAP.ServerAddr, srv.addr());
    assert!(l.LDAP.ServerInsecure && !l.LDAP.ServerStartTLS);
    assert_eq!(l.LDAP.LookupBindDN, SVC_DN);
    assert_eq!(l.LDAP.UserDNSearchFilter, "(uid=%s)");
    assert_eq!(l.GetExpiryDuration("").unwrap(), Duration::from_secs(3600));
    // the TLS settings carry the server name, the legacy-compatible cipher list and no verification bypass
    let tls = l.LDAP.TLS.as_ref().unwrap();
    assert_eq!(tls.ServerName, "127.0.0.1");
    assert_eq!(tls.CipherSuites, s3lite_gostd::vendor::crypto_tls::TLSCiphersBackwardCompatible());
    assert!(!tls.InsecureSkipVerify);
}

#[test]
fn lookup_applies_the_environment_and_the_skip_verify_flag() {
    let srv = Server::dir(testdir::standard());
    let _e = env_with(&[
        ("MINIO_IDENTITY_LDAP_TLS_SKIP_VERIFY", "on"),
        ("MINIO_IDENTITY_LDAP_STS_TRUSTED_PROXIES", "10.0.0.0/8,192.168.1.5"),
        ("MINIO_IDENTITY_LDAP_SERVER_ADDR", &srv.addr()),
    ]);
    let mut c = cfg(&[&lines("127.0.0.1:1")]);
    let (l, err) = ldap::Lookup(&mut c, None);
    assert!(err.is_none(), "{err:?}");
    assert_eq!(l.LDAP.ServerAddr, srv.addr(), "the environment wins over the stored address");
    assert!(l.LDAP.TLS.as_ref().unwrap().InsecureSkipVerify);
    assert!(l.IsSTSTrustedProxy("10.1.2.3") && l.IsSTSTrustedProxy("192.168.1.5"));
    assert!(!l.IsSTSTrustedProxy("192.168.1.6") && !l.IsSTSTrustedProxy("11.0.0.1"));
}

#[test]
fn lookup_reports_invalid_values_and_disables_the_configuration() {
    let _e = clean();
    // nothing configured: disabled, no error
    let mut c = cfg(&[]);
    let (l, err) = ldap::Lookup(&mut c, None);
    assert!(err.is_none() && !l.Enabled());

    let srv = Server::dir(testdir::standard());
    for (extra, want) in [
        ("server_starttls=perhaps", "perhaps"),
        ("tls_skip_verify=nah", "nah"),
        ("sts_trusted_proxies=not-an-ip", "trusted proxy"),
    ] {
        let mut c = cfg(&[&format!("{} {extra}", lines(&srv.addr()))]);
        let (_, err) = ldap::Lookup(&mut c, None);
        let msg = err.unwrap_or_else(|| panic!("{extra} must fail")).to_string();
        assert!(msg.contains(want), "{extra}: {msg}");
    }
    // a server without the search settings does not validate: the configuration ends up disabled
    let mut c = cfg(&[&format!("identity_ldap server_addr={} server_insecure=on", srv.addr())]);
    let (l, err) = ldap::Lookup(&mut c, None);
    assert!(err.is_some());
    assert!(!l.Enabled());
}

#[test]
fn removed_keys_are_dropped_silently_and_unknown_keys_fail() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let mut c = cfg(&[&lines(&srv.addr())]);
    c.get_mut(config::IdentityLDAPSubSys).unwrap().get_mut("_").unwrap().Set("sts_expiry", "1h");
    let (l, err) = ldap::Lookup(&mut c, None);
    assert!(err.is_none(), "{err:?}");
    assert!(l.Enabled());
    c.get_mut(config::IdentityLDAPSubSys).unwrap().get_mut("_").unwrap().Set("bogus_key", "1");
    let (_, err) = ldap::Lookup(&mut c, None);
    assert!(err.unwrap().to_string().contains("bogus_key"));
}

#[test]
fn bind_authenticates_the_user_and_lists_the_group_dns() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let l = lookup(&srv);
    let (res, groups) = l.Bind("alice", "alicepw").unwrap();
    assert_eq!(res.ActualDN, ALICE);
    assert_eq!(res.NormDN, ALICE);
    assert_eq!(res.Attributes["cn"], vec!["Alice A"]);
    assert_eq!(sorted(groups), vec![format!("cn=admins,{GROUPS}"), format!("cn=devs,{GROUPS}")]);
    // the user's own bind happened with the found DN and the given password, between two lookup binds
    let binds = srv.binds();
    // (the first bind is the one of the configuration validation done by `Lookup`)
    let order: Vec<&str> = binds.iter().skip(1).map(|b| b.0.as_str()).collect();
    assert_eq!(order, vec![SVC_DN, ALICE, SVC_DN]);
    assert_eq!(binds[2].1, "alicepw");
}

#[test]
fn bind_failures_are_marked_as_authentication_errors() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let l = lookup(&srv);
    let e = l.Bind("alice", "wrong").unwrap_err();
    assert!(IsAuthError(&e), "{e}");
    assert!(e.to_string().contains("LDAP auth failed for DN uid=alice"), "{e}");
    let e = l.Bind("nobody", "x").unwrap_err();
    assert!(IsAuthError(&e), "{e}");
    assert!(e.to_string().contains("Unable to find user DN"), "{e}");
    // an unreachable directory is an upstream outage, not an authentication failure
    let mut dead = lookup(&srv);
    dead.LDAP.ServerAddr = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    let e = dead.Bind("alice", "alicepw").unwrap_err();
    assert!(!IsAuthError(&e), "{e}");
}

#[test]
fn user_dn_and_groups_are_looked_up_by_short_name() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let l = lookup(&srv);
    let (res, groups) = l.LookupUserDN("bob").unwrap();
    assert_eq!(res.ActualDN, BOB);
    assert_eq!(sorted(groups), vec![format!("cn=Ops Team,{GROUPS}"), format!("cn=devs,{GROUPS}")]);
    let e = l.LookupUserDN("zed").unwrap_err().to_string();
    assert!(e.starts_with("Unable to find user DN"), "{e}");
}

#[test]
fn validated_dn_accepts_short_names_and_dns_under_the_base() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let l = lookup(&srv);
    assert_eq!(l.GetValidatedDNForUsername("alice").unwrap().unwrap().ActualDN, ALICE);
    assert_eq!(l.GetValidatedDNForUsername(ALICE).unwrap().unwrap().ActualDN, ALICE);
    assert!(l.GetValidatedDNForUsername("nobody").unwrap().is_none());
    // a DN that exists but is outside the user base DN is treated as not found
    assert!(l.GetValidatedDNForUsername(&format!("cn=admins,{GROUPS}")).unwrap().is_none());
    // a DN under the base that does not exist
    assert!(l.GetValidatedDNForUsername("uid=ghost,ou=people,dc=example,dc=org").unwrap().is_none());
}

#[test]
fn validated_dn_with_groups_follows_the_same_rules() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let l = lookup(&srv);
    let (res, groups) = l.GetValidatedDNWithGroups("alice").unwrap().unwrap();
    assert_eq!(res.ActualDN, ALICE);
    assert_eq!(sorted(groups), vec![format!("cn=admins,{GROUPS}"), format!("cn=devs,{GROUPS}")]);
    assert!(l.GetValidatedDNWithGroups("nobody").unwrap().is_none());
    // with a full DN the group filter has no username to substitute
    let (res, groups) = l.GetValidatedDNWithGroups(BOB).unwrap().unwrap();
    assert_eq!(res.ActualDN, BOB);
    assert_eq!(sorted(groups), vec![format!("cn=Ops Team,{GROUPS}"), format!("cn=devs,{GROUPS}")]);
    let e = l.GetValidatedDNWithGroups(&format!("cn=admins,{GROUPS}")).unwrap_err().to_string();
    assert!(e.starts_with("Unable to find user DN"), "{e}");
}

#[test]
fn group_dns_are_validated_against_the_group_base() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let l = lookup(&srv);
    let (res, under) = l.GetValidatedGroupDN(None, &format!("cn=admins,{GROUPS}")).unwrap();
    assert!(under && res.unwrap().ActualDN == format!("cn=admins,{GROUPS}"));
    let (res, under) = l.GetValidatedGroupDN(None, ALICE).unwrap();
    assert!(!under && res.is_some(), "exists, but not under the group base DN");
    let (res, under) = l.GetValidatedGroupDN(None, &format!("cn=missing,{GROUPS}")).unwrap();
    assert!(!under && res.is_none());
}

#[test]
fn dn_helpers_classify_and_normalize() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let l = lookup(&srv);
    assert!(l.ParsesAsDN(ALICE) && !l.ParsesAsDN("alice"));
    assert!(l.IsLDAPUserDN(ALICE) && !l.IsLDAPUserDN(&format!("cn=admins,{GROUPS}")) && !l.IsLDAPUserDN("alice"));
    assert!(l.IsLDAPGroupDN(&format!("cn=admins,{GROUPS}")) && !l.IsLDAPGroupDN(ALICE));
    // attribute types are lower-cased and blanks removed, values keep their spelling
    assert_eq!(l.QuickNormalizeDN("UID=Alice, OU=People,DC=Example,DC=Org"), "uid=Alice,ou=People,dc=Example,dc=Org");
    assert_eq!(l.QuickNormalizeDN("not a dn"), "not a dn");
    assert_eq!(l.DecodeDN("uid=al\\69ce,dc=x"), "uid=alice,dc=x");
    assert_eq!(l.DecodeDN("not a dn"), "not a dn");
}

#[test]
fn users_missing_from_the_directory_are_reported_as_not_eligible() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let l = lookup(&srv);
    let ghost = "UID=Ghost,OU=People,DC=Example,DC=Org";
    let gone = l.GetNonEligibleUserDistNames(&[ALICE.to_string(), ghost.to_string(), BOB.to_string()]).unwrap();
    assert_eq!(gone.len(), 1);
    assert_eq!(gone[0].to_lowercase(), "uid=ghost,ou=people,dc=example,dc=org");
    assert!(l.GetNonEligibleUserDistNames(&[]).unwrap().is_empty());
}

#[test]
fn group_memberships_are_listed_per_user_dn() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let l = lookup(&srv);
    let names = HashMap::from([(ALICE.to_string(), "alice".to_string()), (BOB.to_string(), "bob".to_string())]);
    let m = l.LookupGroupMemberships(&[ALICE.to_string(), BOB.to_string()], &names).unwrap();
    assert_eq!(m.len(), 2);
    assert_eq!(m[ALICE].ToSlice().len(), 2);
    assert!(m[ALICE].Contains(&format!("cn=admins,{GROUPS}")));
    assert_eq!(sorted(m[BOB].ToSlice()), vec![format!("cn=Ops Team,{GROUPS}"), format!("cn=devs,{GROUPS}")]);
}

#[test]
fn the_sts_expiry_is_bounded_between_fifteen_minutes_and_a_year() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let l = lookup(&srv);
    assert_eq!(l.GetExpiryDuration("").unwrap(), Duration::from_secs(3600));
    assert_eq!(l.GetExpiryDuration("900").unwrap(), Duration::from_secs(900));
    assert_eq!(l.GetExpiryDuration("31536000").unwrap(), Duration::from_secs(31_536_000));
    for bad in ["899", "31536001", "x", "-1", ""].iter().filter(|s| !s.is_empty()) {
        assert!(l.GetExpiryDuration(bad).is_err(), "{bad}");
    }
}

#[test]
fn config_list_and_info_describe_the_default_configuration() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let s = cfg(&[&lines(&srv.addr())]);
    let l = lookup(&srv);
    let list = l.GetConfigList(&s).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].Type.as_str(), list[0].Name.as_str(), list[0].Enabled), ("ldap", "_", true));
    let info = l.GetConfigInfo(&s, "_").unwrap();
    let keys: Vec<&str> = info.iter().map(|i| i.Key.as_str()).collect();
    assert!(keys.windows(2).all(|w| w[0] <= w[1]), "sorted: {keys:?}");
    let by = |k: &str| info.iter().find(|i| i.Key == k).unwrap_or_else(|| panic!("missing {k}"));
    assert_eq!(by("server_addr").Value, srv.addr());
    assert!(by("server_addr").IsCfg && !by("server_addr").IsEnv);
    assert_eq!(l.GetConfigInfo(&s, "other").unwrap_err().to_string(), "provider configuration not found");
}

#[test]
fn the_legacy_v33_settings_migrate_into_the_default_target() {
    let _e = clean();
    let mut c = cfg(&[]);
    let old = ldap::LegacyConfig { Enabled: false, ServerAddr: "ignored:1".into(), ..Default::default() };
    ldap::SetIdentityLDAP(&mut c, old);
    assert_eq!(c.kv(config::IdentityLDAPSubSys, "_").Get("server_addr"), "");
    let old = ldap::LegacyConfig {
        Enabled: true,
        ServerAddr: "ldap.example.org:636".into(),
        GroupSearchFilter: "(member=%d)".into(),
        GroupSearchBaseDistName: GROUPS.into(),
        UserDNSearchFilter: "(uid=%s)".into(),
        ..Default::default()
    };
    ldap::SetIdentityLDAP(&mut c, old);
    let kv = c.kv(config::IdentityLDAPSubSys, "_");
    assert_eq!(kv.Get("server_addr"), "ldap.example.org:636");
    assert_eq!(kv.Get("group_search_filter"), "(member=%d)");
    assert_eq!(kv.Get("group_search_base_dn"), GROUPS);
    assert!(ldap::Enabled(&kv));
    let json: ldap::LegacyConfig = serde_json::from_str(r#"{"enabled":true,"serverAddr":"a:1","lookupBindDN":"cn=x"}"#).unwrap();
    assert_eq!((json.ServerAddr.as_str(), json.LookupBindDN.as_str()), ("a:1", "cn=x"));
}

#[test]
fn authentication_errors_keep_their_message_and_are_recognized_through_wrapping() {
    let plain = anyhow::anyhow!("boom");
    assert!(!IsAuthError(&plain));
    let wrapped = ldap::wrapAuthError(Some(anyhow::anyhow!("LDAP auth failed"))).unwrap();
    assert_eq!(wrapped.to_string(), "LDAP auth failed");
    assert!(IsAuthError(&wrapped));
    assert!(ldap::wrapAuthError(None).is_none());
    assert!(IsAuthError(&ldap::errAuthentication()));
    assert_eq!(ldap::errAuthentication().to_string(), "ldap authentication failed");
    assert!(ldap::isUserDNNotFoundError(Some(&anyhow::anyhow!("User DN not found for: x"))));
    assert!(!ldap::isUserDNNotFoundError(Some(&plain)) && !ldap::isUserDNNotFoundError(None));
    let _ = Dir::default();
}
