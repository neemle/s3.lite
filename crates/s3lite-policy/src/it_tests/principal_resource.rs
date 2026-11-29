//! Principal, Resource and ResourceSet.
use crate::it_tests::common::{cv, resource_strings};
use crate::domain::policy::*;

#[test]
fn principal_constructors_and_accessors() {
    let star = new_principal("*");
    assert!(star.is_valid());
    assert_eq!(star.aws.to_slice(), vec!["*".to_string()]);
    assert_eq!(new_principal(String::from("a")).aws.to_slice(), vec!["a".to_string()]);
    assert_eq!(new_principal(vec!["a".to_string(), "b".to_string()]).aws.length(), 2);
    assert_eq!(new_principal(vec!["a", "b", "b"]).aws.length(), 2);
    assert_eq!(new_principal(["x", "y", "z"]).aws.length(), 3);
    assert!(!Principal::default().is_valid(), "a principal without members is invalid");
    assert_eq!(new_principal(["b", "a"]).string(), "{[a b]}");
    assert_eq!(Principal::default().string(), "{[]}");
}

#[test]
fn principal_equality_intersection_and_match() {
    let ab = new_principal(["a", "b"]);
    let bc = new_principal(["b", "c"]);
    assert!(ab.equals(&new_principal(["b", "a"])));
    assert!(!ab.equals(&bc));
    assert_eq!(ab.intersection(&bc).to_slice(), vec!["b".to_string()]);
    assert!(new_principal("*").match_("anybody"));
    assert!(new_principal("arn:aws:iam::*:user/dev*").match_("arn:aws:iam::123:user/developer"));
    assert!(!new_principal("alice").match_("bob"));
    assert!(!Principal::default().match_("alice"));
}

#[test]
fn parse_resource_recognises_every_prefix() {
    let resource = parse_resource("arn:aws:s3:::bucket/*").unwrap();
    assert_eq!((resource.type_, resource.pattern.as_str()), (RESOURCE_ARNS3, "bucket/*"));
    let resource = parse_resource("arn:aws:s3tables:::bucket/wh/table/*").unwrap();
    assert_eq!((resource.type_, resource.pattern.as_str()), (RESOURCE_ARNS3_TABLES, "bucket/wh/table/*"));
    let resource = parse_resource("arn:minio:kms:::key-1").unwrap();
    assert_eq!((resource.type_, resource.pattern.as_str()), (RESOURCE_ARNKMS, "key-1"));
    let resource = parse_resource("*").unwrap();
    assert_eq!((resource.type_, resource.pattern.as_str()), (RESOURCE_ARN_ALL, "*"));
    // a bare prefix keeps its text as an "all" pattern
    let resource = parse_resource("arn:aws:s3:::").unwrap();
    assert_eq!((resource.type_, resource.pattern.as_str()), (RESOURCE_ARN_ALL, "arn:aws:s3:::"));
}

#[test]
fn parse_resource_rejects_unknown_and_slash_led_patterns() {
    assert_eq!(parse_resource("bucket").unwrap_err().to_string(), "invalid resource 'bucket'");
    assert_eq!(parse_resource("").unwrap_err().to_string(), "invalid resource ''");
    assert_eq!(
        parse_resource("arn:aws:s3:::/obj").unwrap_err().to_string(),
        "invalid resource 'arn:aws:s3:::/obj' - starts with '/' will not match a bucket"
    );
    assert!(parse_resource("arn:aws:s3:::/obj").unwrap_err().downcast_ref::<Error>().is_some());
}

#[test]
fn strict_unit_kms_resource_rejects_path_separators_and_dots() {
    for pattern in ["key/name", "key\\name", "key.name"] {
        let resource = parse_resource(&format!("arn:minio:kms:::{pattern}")).unwrap();
        assert!(!resource.is_valid(), "{pattern}");
    }
    assert!(parse_resource("arn:minio:kms:::key-1").unwrap().is_valid());
}

#[test]
fn a_resource_without_an_arn_type_is_invalid() {
    let unknown = Resource::default();
    assert!(!unknown.is_valid());
    assert_eq!(unknown.ensure_valid().unwrap_err().to_string(), "invalid resource");
    assert_eq!(unknown.validate_bucket("b").unwrap_err().to_string(), "invalid resource");
}

#[test]
fn bare_arn_detection() {
    assert!(parse_resource("arn:aws:s3:::").unwrap().is_bare_arn());
    assert!(parse_resource("arn:aws:s3tables:::").unwrap().is_bare_arn());
    assert!(parse_resource("arn:minio:kms:::").unwrap().is_bare_arn());
    assert!(!parse_resource("*").unwrap().is_bare_arn(), "the plain star names every resource");
    assert!(!parse_resource("arn:aws:s3:::b").unwrap().is_bare_arn());
    assert!(!Resource { pattern: "other".into(), type_: RESOURCE_ARN_ALL }.is_bare_arn());
}

#[test]
fn resource_match_wildcards_and_clean_paths() {
    let resource = new_resource("bucket/*");
    assert!(resource.match_resource("bucket/object"));
    assert!(resource.match_resource("bucket/a/b/c"));
    assert!(!resource.match_resource("other/object"));
    assert!(new_resource("bucket/obj").match_resource("bucket//obj"), "a path that cleans to the pattern matches");
    assert!(!new_resource("bucket/obj").match_resource("bucket/obj2"));
    assert!(new_resource("b?cket").match_resource("bucket"));
    assert!(!new_resource(".").match_resource(""), "an empty path cleans to '.' which is never a match by itself");
    // dot segments are resolved before the comparison
    assert!(new_resource("b/o").match_resource("a/../b/o"));
    assert!(new_resource("../x").match_resource("../x"), "a relative path keeps leading parent segments");
    assert!(new_resource("../../x").match_resource("a/../../../x"));
    assert!(!new_resource("x").match_resource("../x"));
    assert!(new_resource("/").match_resource("/.."), "the parent of the root is the root");
    assert!(new_resource("b").match_resource("b/./"));
    assert!(!new_resource("b").match_resource("a/.."), "a path that cleans to '.' matches nothing by equality");
}

#[test]
fn resource_match_substitutes_policy_variables() {
    let resource = new_resource("bucket/${aws:username}/*");
    let alice = cv(&[("username", &["alice"])]);
    assert!(resource.match_("bucket/alice/file", &alice));
    assert!(!resource.match_("bucket/bob/file", &alice));
    // an empty first value, a missing key and an empty value list leave the variable unexpanded
    let empty = cv(&[("username", &[""])]);
    assert!(!resource.match_("bucket/alice/file", &empty));
    assert!(resource.match_("bucket/${aws:username}/file", &empty), "the literal variable text is what is left");
    assert!(!resource.match_("bucket/alice/file", &cv(&[])));
    // only the first value counts
    assert!(resource.match_("bucket/alice/x", &cv(&[("username", &["alice", "bob"])])));
    // keys that are not common keys are not substituted
    let unknown = new_resource("bucket/${foo}/*");
    assert!(!unknown.match_("bucket/bar/x", &cv(&[("foo", &["bar"])])));
    // malformed variables stay literal
    assert!(new_resource("a$b").match_resource("a$b"));
    assert!(new_resource("a${b").match_resource("a${b"));
    assert!(new_resource("$").match_resource("$"));
    assert!(new_resource("a$$").match_resource("a$$"));
    assert!(new_resource("a${x}").match_("a${x}", &cv(&[])));
    // two variables in one pattern
    let both = new_resource("${aws:username}-${jwt:sub}");
    assert!(both.match_("al-sub1", &cv(&[("username", &["al"]), ("sub", &["sub1"])])));
}

#[test]
fn resource_validate_bucket() {
    assert!(new_resource("bucket/*").validate_bucket("bucket").is_ok());
    assert!(new_resource("*").validate_bucket("anything").is_ok());
    assert!(new_resource("buck*").validate_bucket("bucket").is_ok());
    assert_eq!(new_resource("other/*").validate_bucket("bucket").unwrap_err().to_string(), "bucket name does not match");
    assert_eq!(new_resource("/x").validate_bucket("bucket").unwrap_err().to_string(), "invalid resource");
}

#[test]
fn resource_set_constructors_and_operations() {
    assert_eq!(new_resource_set(new_resource("a")).len(), 1);
    assert_eq!(new_resource_set(vec![new_resource("a"), new_resource("b")]).len(), 2);
    assert_eq!(new_resource_set([new_resource("a"), new_resource("a")]).len(), 1);
    assert!(new_resource_set(()).is_blank());
    assert!(new_resource_set(()).is_empty());

    let mut set = resource_strings(&["b/*", "a/*"]);
    assert_eq!(set.string(), "[arn:aws:s3:::a/* arn:aws:s3:::b/*]");
    assert_eq!(set.to_slice().len(), 2);
    set.add_entry(new_resource("c/*"));
    assert_eq!(set.len(), 3);
    assert!(set.equals(&resource_strings(&["a/*", "b/*", "c/*"])));
    assert!(!set.equals(&resource_strings(&["a/*"])));
    assert_eq!(set.intersection(&resource_strings(&["b/*", "z/*"])), resource_strings(&["b/*"]));

    assert!(set.match_resource("b/x"));
    assert!(!set.match_resource("z/x"));
    assert!(resource_strings(&["u/${aws:username}"]).match_("u/al", &cv(&[("username", &["al"])])));
    assert!(!ResourceSet::default().match_resource("anything"));

    assert_eq!((&set).into_iter().count(), 3);

    assert_eq!(set.clone().into_iter().count(), 3);
    set.clear(); // DerefMut to the BTreeSet
    assert!(set.is_empty());
}

#[test]
fn resource_set_strict_validation_rejects_bare_arns() {
    assert!(resource_strings(&["b/*"]).validate_strict().is_ok());
    let bare = new_resource_set(parse_resource("arn:aws:s3:::").unwrap());
    let message = bare.validate_strict().unwrap_err().to_string();
    assert!(message.starts_with("invalid resource 'arn:aws:s3:::' - an ARN prefix with no resource after it"), "{message}");
    assert!(message.ends_with("or use 'arn:aws:s3:::*' to mean every resource under that prefix"), "{message}");
}
