//! ID, Effect, Action / AdminAction newtypes, the typed Error and string interning.
use s3lite_policy::domain::policy::*;

#[test]
fn intern_returns_one_allocation_per_distinct_string() {
    let a = intern("types-intern-a");
    let b = intern(&String::from("types-intern-a"));
    assert_eq!(a, "types-intern-a");
    assert!(std::ptr::eq(a.as_ptr(), b.as_ptr()), "equal strings must share the leaked allocation");
    let c = intern("types-intern-c");
    assert!(!std::ptr::eq(a.as_ptr(), c.as_ptr()));
}

#[test]
fn errorf_is_a_typed_policy_error() {
    let e = Errorf("something is wrong");
    assert_eq!(e.to_string(), "something is wrong");
    let typed = e.downcast_ref::<Error>().expect("downcast to policy::Error");
    assert_eq!(typed.Error(), "something is wrong");
    assert_eq!(typed.Unwrap(), "something is wrong");
    assert_eq!(format!("{typed}"), "something is wrong");
    let boxed: Box<dyn std::error::Error> = Box::new(typed.clone());
    assert_eq!(boxed.to_string(), "something is wrong");
}

#[test]
fn id_accessors_and_comparisons() {
    let id = ID::from("my-id");
    assert!(!id.is_empty());
    assert!(!id.IsEmpty());
    assert!(id.IsValid());
    assert_eq!(id.String(), "my-id");
    assert_eq!(id.to_string(), "my-id");
    assert!(id == *"my-id");
    assert!(id == "my-id");
    assert!(id == String::from("my-id"));
    assert!(id != "other");
    assert_eq!(ID::from(String::from("x")), ID("x".to_string()));
    let empty = ID::default();
    assert!(empty.is_empty() && empty.IsEmpty());
    assert_eq!(serde_json::to_string(&id).unwrap(), "\"my-id\"");
    assert_eq!(serde_json::from_str::<ID>("\"abc\"").unwrap(), ID("abc".to_string()));
}

#[test]
fn effect_decides_allow_and_deny() {
    assert!(Allow.IsAllowed(true));
    assert!(!Allow.IsAllowed(false));
    assert!(!Deny.IsAllowed(true));
    assert!(Deny.IsAllowed(false));
    assert!(Allow.IsValid() && Deny.IsValid());
    assert!(!Effect::default().IsValid());
    assert!(!Effect::from("allow").IsValid(), "effects are case sensitive");
    assert_eq!(Allow.String(), "Allow");
    assert_eq!(Deny.to_string(), "Deny");
    assert_eq!(Effect::from("Allow"), Allow);
    assert_eq!(serde_json::to_string(&Deny).unwrap(), "\"Deny\"");
    assert_eq!(serde_json::from_str::<Effect>("\"Allow\"").unwrap(), Allow);
}

#[test]
fn action_newtypes_convert_and_print() {
    let a = Action::from("s3:GetObject");
    assert_eq!(a, GetObjectAction);
    assert_eq!(a.String(), "s3:GetObject");
    assert_eq!(a.as_str(), "s3:GetObject");
    assert_eq!(a.to_string(), "s3:GetObject");
    assert!(a == *"s3:GetObject");
    assert!(a == "s3:GetObject");
    assert_eq!(Action::from(String::from("s3:GetObject")), a);
    assert_eq!(serde_json::to_string(&a).unwrap(), "\"s3:GetObject\"");
    assert_eq!(serde_json::from_str::<Action>("\"s3:PutObject\"").unwrap(), PutObjectAction);

    let adm = AdminAction::from("admin:Heal");
    assert_eq!(adm, HealAdminAction);
    assert_eq!(adm.String(), "admin:Heal");
    assert_eq!(adm.as_str(), "admin:Heal");
    assert_eq!(adm.to_string(), "admin:Heal");
    assert!(adm == *"admin:Heal");
    assert!(adm == "admin:Heal");
    assert_eq!(AdminAction::from(String::from("admin:Heal")), adm);
    assert_eq!(serde_json::to_string(&adm).unwrap(), "\"admin:Heal\"");
    assert_eq!(serde_json::from_str::<AdminAction>("\"admin:Heal\"").unwrap(), adm);

    assert_eq!(Action::from(adm), Action("admin:Heal"));
    assert_eq!(AdminAction::from(Action("admin:Heal")), adm);
    let kms: KMSAction = AllKMSActions;
    assert_eq!(kms, KMSAllActions, "the legacy name is the same constant");
}

#[test]
fn legacy_names_alias_the_go_names() {
    assert_eq!(AssumeRoleWithLDAPIdentityAction, AssumeRoleLDAPIdentityAction);
    assert_eq!(AssumeRoleWithCertificateAction, AssumeRoleWithClientCertificateAction);
    assert_eq!(AssumeRoleLDAPIdentityAction.as_str(), "sts:AssumeRoleLDAPIdentity");
}
