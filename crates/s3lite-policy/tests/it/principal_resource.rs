//! Principal, Resource and ResourceSet.
use crate::common::cv;
use s3lite_policy::domain::policy::*;

#[test]
fn principal_constructors_and_accessors() {
    let star = NewPrincipal("*");
    assert!(star.IsValid());
    assert_eq!(star.AWS.ToSlice(), vec!["*".to_string()]);
    assert_eq!(NewPrincipal(String::from("a")).AWS.ToSlice(), vec!["a".to_string()]);
    assert_eq!(NewPrincipal(vec!["a".to_string(), "b".to_string()]).AWS.Len(), 2);
    assert_eq!(NewPrincipal(vec!["a", "b", "b"]).AWS.Len(), 2);
    assert_eq!(NewPrincipal(["x", "y", "z"]).AWS.Len(), 3);
    assert!(!Principal::default().IsValid(), "a principal without members is invalid");
    assert_eq!(NewPrincipal(["b", "a"]).String(), "{[a b]}");
    assert_eq!(Principal::default().String(), "{[]}");
    assert_eq!(NewPrincipal("a").Clone(), NewPrincipal("a"));
}

#[test]
fn principal_equality_intersection_and_match() {
    let ab = NewPrincipal(["a", "b"]);
    let bc = NewPrincipal(["b", "c"]);
    assert!(ab.Equals(&NewPrincipal(["b", "a"])));
    assert!(!ab.Equals(&bc));
    assert_eq!(ab.Intersection(&bc).ToSlice(), vec!["b".to_string()]);
    assert!(NewPrincipal("*").Match("anybody"));
    assert!(NewPrincipal("arn:aws:iam::*:user/dev*").Match("arn:aws:iam::123:user/developer"));
    assert!(!NewPrincipal("alice").Match("bob"));
    assert!(!Principal::default().Match("alice"));
}

#[test]
fn parse_resource_recognises_every_prefix() {
    let r = ParseResource("arn:aws:s3:::bucket/*").unwrap();
    assert_eq!((r.Type, r.Pattern.as_str()), (ResourceARNS3, "bucket/*"));
    let r = ParseResource("arn:aws:s3tables:::bucket/wh/table/*").unwrap();
    assert_eq!((r.Type, r.Pattern.as_str()), (ResourceARNS3Tables, "bucket/wh/table/*"));
    let r = ParseResource("arn:minio:kms:::key-1").unwrap();
    assert_eq!((r.Type, r.Pattern.as_str()), (ResourceARNKMS, "key-1"));
    let r = ParseResource("*").unwrap();
    assert_eq!((r.Type, r.Pattern.as_str()), (ResourceARNAll, "*"));
    // a bare prefix keeps its text as an "all" pattern
    let r = ParseResource("arn:aws:s3:::").unwrap();
    assert_eq!((r.Type, r.Pattern.as_str()), (ResourceARNAll, "arn:aws:s3:::"));
}

#[test]
fn parse_resource_rejects_unknown_and_slash_led_patterns() {
    assert_eq!(ParseResource("bucket").unwrap_err().to_string(), "invalid resource 'bucket'");
    assert_eq!(ParseResource("").unwrap_err().to_string(), "invalid resource ''");
    assert_eq!(
        ParseResource("arn:aws:s3:::/obj").unwrap_err().to_string(),
        "invalid resource 'arn:aws:s3:::/obj' - starts with '/' will not match a bucket"
    );
    assert!(ParseResource("arn:aws:s3:::/obj").unwrap_err().downcast_ref::<Error>().is_some());
}

#[test]
fn bare_arn_detection() {
    assert!(ParseResource("arn:aws:s3:::").unwrap().IsBareARN());
    assert!(ParseResource("arn:aws:s3tables:::").unwrap().IsBareARN());
    assert!(ParseResource("arn:minio:kms:::").unwrap().IsBareARN());
    assert!(!ParseResource("*").unwrap().IsBareARN(), "the plain star names every resource");
    assert!(!ParseResource("arn:aws:s3:::b").unwrap().IsBareARN());
    assert!(!Resource { Pattern: "other".into(), Type: ResourceARNAll }.IsBareARN());
}

#[test]
fn resource_match_wildcards_and_clean_paths() {
    let r = NewResource("bucket/*");
    assert!(r.MatchResource("bucket/object"));
    assert!(r.MatchResource("bucket/a/b/c"));
    assert!(!r.MatchResource("other/object"));
    assert!(NewResource("bucket/obj").MatchResource("bucket//obj"), "a path that cleans to the pattern matches");
    assert!(!NewResource("bucket/obj").MatchResource("bucket/obj2"));
    assert!(NewResource("b?cket").MatchResource("bucket"));
    assert!(!NewResource(".").MatchResource(""), "an empty path cleans to '.' which is never a match by itself");
    // dot segments are resolved before the comparison
    assert!(NewResource("b/o").MatchResource("a/../b/o"));
    assert!(NewResource("../x").MatchResource("../x"), "a relative path keeps leading parent segments");
    assert!(NewResource("../../x").MatchResource("a/../../../x"));
    assert!(!NewResource("x").MatchResource("../x"));
    assert!(NewResource("/").MatchResource("/.."), "the parent of the root is the root");
    assert!(NewResource("b").MatchResource("b/./"));
    assert!(!NewResource("b").MatchResource("a/.."), "a path that cleans to '.' matches nothing by equality");
}

#[test]
fn resource_match_substitutes_policy_variables() {
    let r = NewResource("bucket/${aws:username}/*");
    let alice = cv(&[("username", &["alice"])]);
    assert!(r.Match("bucket/alice/file", &alice));
    assert!(!r.Match("bucket/bob/file", &alice));
    // an empty first value, a missing key and an empty value list leave the variable unexpanded
    let empty = cv(&[("username", &[""])]);
    assert!(!r.Match("bucket/alice/file", &empty));
    assert!(r.Match("bucket/${aws:username}/file", &empty), "the literal variable text is what is left");
    assert!(!r.Match("bucket/alice/file", &cv(&[])));
    // only the first value counts
    assert!(r.Match("bucket/alice/x", &cv(&[("username", &["alice", "bob"])])));
    // keys that are not common keys are not substituted
    let unknown = NewResource("bucket/${foo}/*");
    assert!(!unknown.Match("bucket/bar/x", &cv(&[("foo", &["bar"])])));
    // malformed variables stay literal
    assert!(NewResource("a$b").MatchResource("a$b"));
    assert!(NewResource("a${b").MatchResource("a${b"));
    assert!(NewResource("$").MatchResource("$"));
    assert!(NewResource("a$$").MatchResource("a$$"));
    assert!(NewResource("a${x}").Match("a${x}", &cv(&[])));
    // two variables in one pattern
    let both = NewResource("${aws:username}-${jwt:sub}");
    assert!(both.Match("al-sub1", &cv(&[("username", &["al"]), ("sub", &["sub1"])])));
}

#[test]
fn resource_validate_bucket() {
    assert!(NewResource("bucket/*").ValidateBucket("bucket").is_ok());
    assert!(NewResource("*").ValidateBucket("anything").is_ok());
    assert!(NewResource("buck*").ValidateBucket("bucket").is_ok());
    assert_eq!(NewResource("other/*").ValidateBucket("bucket").unwrap_err().to_string(), "bucket name does not match");
    assert_eq!(NewResource("/x").ValidateBucket("bucket").unwrap_err().to_string(), "invalid resource");
}

#[test]
fn resource_set_constructors_and_operations() {
    assert_eq!(NewResourceSet(NewResource("a")).len(), 1);
    assert_eq!(NewResourceSet(vec![NewResource("a"), NewResource("b")]).len(), 2);
    assert_eq!(NewResourceSet([NewResource("a"), NewResource("a")]).len(), 1);
    assert!(NewResourceSet(()).IsEmpty());
    assert!(NewResourceSet(()).is_empty());

    let mut set = NewResourceStrings(&["b/*", "a/*"]);
    assert_eq!(set.String(), "[arn:aws:s3:::a/* arn:aws:s3:::b/*]");
    assert_eq!(set.ToSlice().len(), 2);
    set.Add(NewResource("c/*"));
    assert_eq!(set.len(), 3);
    assert_eq!(set.Clone(), set);
    assert!(set.Equals(&NewResourceStrings(&["a/*", "b/*", "c/*"])));
    assert!(!set.Equals(&NewResourceStrings(&["a/*"])));
    assert_eq!(set.Intersection(&NewResourceStrings(&["b/*", "z/*"])), NewResourceStrings(&["b/*"]));

    assert!(set.MatchResource("b/x"));
    assert!(!set.MatchResource("z/x"));
    assert!(NewResourceStrings(&["u/${aws:username}"]).Match("u/al", &cv(&[("username", &["al"])])));
    assert!(!ResourceSet::default().MatchResource("anything"));

    assert_eq!((&set).into_iter().count(), 3);

    assert_eq!(set.clone().into_iter().count(), 3);
    set.clear(); // DerefMut to the BTreeSet
    assert!(set.is_empty());
}

#[test]
fn resource_set_strict_validation_rejects_bare_arns() {
    assert!(NewResourceStrings(&["b/*"]).ValidateStrict().is_ok());
    let bare = NewResourceSet(ParseResource("arn:aws:s3:::").unwrap());
    let msg = bare.ValidateStrict().unwrap_err().to_string();
    assert!(msg.starts_with("invalid resource 'arn:aws:s3:::' - an ARN prefix with no resource after it"), "{msg}");
    assert!(msg.ends_with("or use 'arn:aws:s3:::*' to mean every resource under that prefix"), "{msg}");
}
