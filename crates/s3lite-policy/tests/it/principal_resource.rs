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
fn resource_constructors_set_the_arn_type() {
    let s3 = NewResource("bucket/*");
    assert_eq!((s3.Type, s3.Pattern.as_str()), (ResourceARNS3, "bucket/*"));
    let kms = NewKMSResource("key");
    assert_eq!(kms.Type, ResourceARNKMS);
    let tables = NewS3TablesResource("bucket/wh");
    assert_eq!(tables.Type, ResourceARNS3Tables);
    assert_eq!(ResourceARNS3.String(), "arn:aws:s3:::");
    assert_eq!(ResourceARNS3Tables.String(), "arn:aws:s3tables:::");
    assert_eq!(ResourceARNKMS.String(), "arn:minio:kms:::");
    assert_eq!(ResourceARNAll.String(), "*");
    assert_eq!(unknownARN.String(), "");
    assert_eq!(NewResource("b/o").String(), "arn:aws:s3:::b/o");
    assert_eq!(NewResource("b/o").to_string(), "arn:aws:s3:::b/o");
    assert_eq!(ARNPrefixToType.len(), 4);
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
fn resource_validity() {
    assert!(NewResource("bucket/*").IsValid());
    assert!(!NewResource("").IsValid());
    assert!(!NewResource("/bucket").IsValid());
    assert!(!Resource::default().IsValid(), "the unknown ARN type is invalid");
    assert!(!NewS3TablesResource("/x").IsValid());
    assert!(NewKMSResource("my-key").IsValid());
    assert!(!NewKMSResource("a/b").IsValid());
    assert!(!NewKMSResource("a.b").IsValid());
    assert!(!NewKMSResource("a\\b").IsValid());
    assert!(Resource { Type: ResourceARNAll, Pattern: "*".into() }.IsValid());
    assert!(NewResource("bucket").Validate().is_ok());
    assert_eq!(NewResource("").Validate().unwrap_err().to_string(), "invalid resource");
}

#[test]
fn resource_pattern_kinds() {
    assert!(NewResource("bucket").IsBucketPattern());
    assert!(NewResource("*").IsBucketPattern());
    assert!(!NewResource("bucket/*").IsBucketPattern());
    let set = NewResourceStrings(&["bucket"]);
    assert!(set.BucketResourceExists() && !set.ObjectResourceExists());
    let set = NewResourceStrings(&["bucket/*"]);
    assert!(!set.BucketResourceExists() && set.ObjectResourceExists());
    let set = NewResourceStrings(&["*"]);
    assert!(set.BucketResourceExists() && set.ObjectResourceExists());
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

    let by_ref: Vec<&Resource> = (&set).into_iter().collect();
    assert_eq!(by_ref.len(), 3);
    let owned: Vec<Resource> = set.clone().into_iter().collect();
    assert_eq!(owned.len(), 3);
    set.clear(); // DerefMut to the BTreeSet
    assert!(set.is_empty());
}

#[test]
fn resource_set_validation() {
    let s3 = NewResourceStrings(&["b/*"]);
    assert!(s3.ValidateS3().is_ok() && s3.Validate().is_ok() && s3.ValidateVectors().is_ok());
    let msg = s3.ValidateKMS().unwrap_err().to_string();
    assert_eq!(msg, "resource 'arn:aws:s3:::b/*' type is not KMS");
    assert_eq!(s3.ValidateTable().unwrap_err().to_string(), "resource 'arn:aws:s3:::b/*' type is not S3 Tables");
    let kms = NewResourceSet(NewKMSResource("k"));
    assert!(kms.ValidateKMS().is_ok());
    assert_eq!(kms.ValidateS3().unwrap_err().to_string(), "resource 'arn:minio:kms:::k' type is not S3");
    let tables = NewResourceSet(NewS3TablesResource("b/wh"));
    assert!(tables.ValidateTable().is_ok());
    // the "all" type passes every namespace
    let all = NewResourceSet(Resource { Type: ResourceARNAll, Pattern: "*".into() });
    assert!(all.ValidateS3().is_ok() && all.ValidateKMS().is_ok() && all.ValidateTable().is_ok());
    // an invalid member is reported by Validate
    let bad = NewResourceSet(NewResource(""));
    assert_eq!(bad.ValidateS3().unwrap_err().to_string(), "invalid resource");

    assert!(NewResourceStrings(&["b/*"]).ValidateBucket("b").is_ok());
    assert!(NewResourceStrings(&["b/*", "c/*"]).ValidateBucket("b").is_err());
}

#[test]
fn resource_set_strict_validation_rejects_bare_arns() {
    assert!(NewResourceStrings(&["b/*"]).ValidateStrict().is_ok());
    let bare = NewResourceSet(ParseResource("arn:aws:s3:::").unwrap());
    let msg = bare.ValidateStrict().unwrap_err().to_string();
    assert!(msg.starts_with("invalid resource 'arn:aws:s3:::' - an ARN prefix with no resource after it"), "{msg}");
    assert!(msg.ends_with("or use 'arn:aws:s3:::*' to mean every resource under that prefix"), "{msg}");
}
