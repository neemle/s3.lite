use super::{identity::{ldap, openid, plugin as authn, tls}, policy::{opa, plugin as authz}, *};
use std::collections::HashMap;
use std::sync::Once;

pub(crate) fn lock_defaults() -> parking_lot::MutexGuard<'static, ()> {
    static CONFIGURATION: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    CONFIGURATION.lock()
}

pub(crate) fn kvs(settings: &[(&str, &str)]) -> KVS {
    KVS(settings.iter().map(|&(key, value)| KV {
        key: key.into(),
        value: value.into(),
        ..Default::default()
    }).collect())
}

pub(crate) fn configured(subsystem: &str, targets: &[(&str, &[(&str, &str)])]) -> Config {
    register();
    Config(HashMap::from([(
        subsystem.into(),
        targets.iter().map(|(target, settings)| ((*target).into(), kvs(settings))).collect(),
    )]))
}

fn register() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| {
        register_default_kvs(HashMap::from([
            (IDENTITY_LDAP_SUB_SYS.into(), ldap::DEFAULT_KVS.clone()),
            (IDENTITY_OPEN_ID_SUB_SYS.into(), openid::DEFAULT_KVS.clone()),
            (IDENTITY_PLUGIN_SUB_SYS.into(), authn::DEFAULT_KVS.clone()),
            (IDENTITY_TLS_SUB_SYS.into(), tls::DEFAULT_KVS.clone()),
            (POLICY_OPA_SUB_SYS.into(), opa::DEFAULT_KVS.clone()),
            (POLICY_PLUGIN_SUB_SYS.into(), authz::DEFAULT_KVS.clone()),
        ]));
        register_help_sub_sys(HashMap::from([
            (IDENTITY_LDAP_SUB_SYS.into(), ldap::HELP.clone()),
            (IDENTITY_OPEN_ID_SUB_SYS.into(), openid::HELP.clone()),
            (IDENTITY_PLUGIN_SUB_SYS.into(), authn::HELP.clone()),
            (IDENTITY_TLS_SUB_SYS.into(), tls::HELP.clone()),
            (POLICY_OPA_SUB_SYS.into(), opa::HELP.clone()),
            (POLICY_PLUGIN_SUB_SYS.into(), authz::HELP.clone()),
        ]));
    });
}

#[test]
fn authentication_and_policy_help_identifies_secret_settings_and_safe_defaults() {
    let _settings = lock_defaults();
    register();
    for (help, key) in [
        (&*ldap::HELP, "lookup_bind_password"),
        (&*openid::HELP, "client_secret"),
        (&*authn::HELP, "auth_token"),
        (&*authz::HELP, "auth_token"),
        (&*opa::HELP, "auth_token"),
    ] {
        let (entry, present) = help.lookup(key);
        assert!(present, "missing operator help for {key}");
        assert!(entry.sensitive && entry.secret, "{key} must be treated as a secret");
    }
    assert_eq!(tls::DEFAULT_KVS.get_value("skip_verify"), "off");
    assert_eq!(authz::DEFAULT_KVS.get_value("enable_http2"), "off");
    let (tls, present) = tls::HELP.lookup("skip_verify");
    assert!(present);
    assert_eq!(tls.type_, "on|off");
}

#[test]
fn admin_identity_queries_require_registered_configuration_defaults() {
    struct Restore(HashMap<String, KVS>);
    impl Drop for Restore {
        fn drop(&mut self) {
            DEFAULT_KVS.write().extend(std::mem::take(&mut self.0));
        }
    }

    let _settings = lock_defaults();
    register();
    let mut defaults = DEFAULT_KVS.write();
    let _restore = Restore([IDENTITY_OPEN_ID_SUB_SYS, IDENTITY_LDAP_SUB_SYS].into_iter()
        .map(|subsystem| (subsystem.into(), defaults.remove(subsystem).unwrap())).collect());
    drop(defaults);
    let saved = Config::default();
    let ldap = ldap::Config::default();
    let openid = openid::Config::default();

    assert!(ldap.get_config_info(&saved, DEFAULT).unwrap_err().to_string().contains("unknown subsystem"));
    assert!(openid.get_config_list(&saved).unwrap_err().to_string().contains("does not exist"));
    assert!(openid.get_config_info(&saved, DEFAULT).unwrap_err().to_string().contains("does not exist"));
}
