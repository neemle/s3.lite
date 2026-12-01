use super::KV;

#[test]
fn debug_redacts_the_lookup_bind_password_and_keeps_ordinary_values() {
    let password = KV {
        key: "lookup_bind_password".into(),
        value: "test-bind-secret".into(),
        hidden_if_empty: false,
    };
    let debug = format!("{password:?}");
    assert!(debug.contains("lookup_bind_password"));
    assert!(debug.contains("*redacted*"));
    assert!(!debug.contains(&password.value));

    let ordinary = KV {
        key: "lookup_bind_dn".into(),
        value: "uid=lookup,dc=example,dc=test".into(),
        hidden_if_empty: false,
    };
    let debug = format!("{ordinary:?}");
    assert!(debug.contains("lookup_bind_dn"));
    assert!(debug.contains(&ordinary.value));
}
