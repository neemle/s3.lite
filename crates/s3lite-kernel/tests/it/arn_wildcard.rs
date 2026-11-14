use s3lite_kernel::domain::kernel::{arn, wildcard};

#[test]
fn iam_role_arn_string_and_parse_roundtrip() {
    let a = arn::NewIAMRoleARN("my-role/x.y_z", "us-east-1").unwrap();
    assert_eq!(a.Partition, "minio");
    assert_eq!(a.Service, "iam");
    assert_eq!(a.ResourceType, "role");
    assert_eq!(a.String(), "arn:minio:iam:us-east-1::role/my-role/x.y_z");
    assert_eq!(a.to_string(), a.String());
    assert_eq!(arn::Parse(&a.String()).unwrap(), a);
    // empty region is allowed
    let b = arn::NewIAMRoleARN("r", "").unwrap();
    assert_eq!(b.String(), "arn:minio:iam:::role/r");
    assert_eq!(arn::Parse("arn:minio:iam:::role/r").unwrap(), b);
}

#[test]
fn new_arn_rejects_ids_not_ending_in_the_valid_alphabet() {
    // the regexp is anchored at the end only, so the last character decides
    assert!(arn::NewIAMRoleARN("ok", "").is_ok());
    assert!(arn::NewIAMRoleARN("has space ok", "").is_ok());
    let e = arn::NewIAMRoleARN("bad id!", "").unwrap_err();
    assert_eq!(e.to_string(), "invalid resource ID: bad id!");
    assert_eq!(arn::NewIAMRoleARN("", "").unwrap_err().to_string(), "invalid resource ID: ");
}

#[test]
fn parse_reports_the_first_bad_field() {
    let cases = [
        ("", "invalid ARN string format"),
        ("arn:minio:iam:us:role", "invalid ARN string format"),
        ("arn:minio:iam:us::role/x:extra", "invalid ARN string format"),
        ("urn:aws:iam:us::role/x", "invalid ARN string format"),
        ("arn:aws:iam:us::role/x", "invalid ARN - bad partition field"),
        ("arn:minio:s3:us::role/x", "invalid ARN - bad service field"),
        ("arn:minio:iam:us:123:role/x", "invalid ARN - unsupported account-id field"),
        ("arn:minio:iam:us::role", "invalid ARN - resource does not contain a \"/\""),
        ("arn:minio:iam:us::user/x", "invalid ARN: resource type is invalid"),
        ("arn:minio:iam:us::role/bad!", "invalid resource ID: bad!"),
    ];
    for (input, want) in cases {
        assert_eq!(arn::Parse(input).unwrap_err().to_string(), want, "{input:?}");
    }
}

#[test]
fn parse_keeps_slashes_inside_the_resource_id() {
    let a = arn::Parse("arn:minio:iam:eu::role/a/b/c").unwrap();
    assert_eq!(a.ResourceID, "a/b/c");
    assert_eq!(a.Region, "eu");
}

#[test]
fn wildcard_match_basics() {
    use wildcard::Match;
    assert!(Match("", ""));
    assert!(!Match("", "a"));
    assert!(Match("*", ""));
    assert!(Match("*", "anything/at/all"));
    assert!(Match("a*", "a"));
    assert!(Match("a*", "abc"));
    assert!(!Match("a*", "ba"));
    assert!(Match("*c", "abc"));
    assert!(!Match("*c", "abd"));
    assert!(Match("a*c", "abbbc"));
    assert!(Match("a*b*c", "aXXbYYc"));
    assert!(!Match("a*b*c", "aXXbYY"));
    assert!(Match("a?c", "abc"));
    assert!(!Match("a?c", "ac"));
    assert!(!Match("a?c", "abbc"));
    assert!(Match("a**b", "axxb"));
    assert!(Match("bucket/*/obj", "bucket/dir/sub/obj"));
    assert!(!Match("exact", "exact2"));
}

#[test]
fn wildcard_go_table_cases() {
    use wildcard::{Match, MatchSimple};
    assert!(!Match("a?", "a"));
    assert!(!Match("my-bucket/mnop*?", "my-bucket/mnop"));
    assert!(Match("my-bucket/mnop*?and", "my-bucket/mnopqand"));
    assert!(Match("my-bucket/mnop*?and?", "my-bucket/mnopqanda"));
    assert!(!Match("my-bucket/abc????", "my-bucket/abcde"));
    assert!(Match("my-bucket/In*/Ka*/Ban", "my-bucket/India/State1/State2/Karnataka/Area1/Area2/Area3/Ban"));
    // MatchSimple lets a trailing '?' run out of input and keeps '*?' tails working
    assert!(MatchSimple("a?", "a"));
    assert!(MatchSimple("a?b", "a"));
    assert!(MatchSimple("a*?b", "aXb"));
    assert!(MatchSimple("*", "x"));
    assert!(MatchSimple("", ""));
    assert!(!MatchSimple("", "x"));
    assert!(!MatchSimple("abc", "abd"));
    // '?' consumes one byte, not one character
    assert!(!Match("?", "é"));
    assert!(Match("??", "é"));
}

#[test]
fn wildcard_has() {
    assert!(wildcard::Has("a*"));
    assert!(wildcard::Has("?"));
    assert!(!wildcard::Has("plain/path"));
    assert!(!wildcard::Has(""));
}

#[test]
fn wildcard_prefix_matching() {
    use wildcard::MatchAsPatternPrefix as m;
    assert!(m("abc*", "ab"));
    assert!(m("abc*", "abcdef"), "a star accepts anything after it");
    assert!(m("abc", "abc"));
    assert!(m("abc", ""));
    assert!(!m("abc", "abd"));
    assert!(!m("abc", "abcd"), "text longer than a star-less pattern");
    assert!(m("a?c", "aXc"));
    assert!(m("a?c", "aX"));
    assert!(!m("a?c", "aXd"));
    assert!(m("", ""));
    assert!(!m("", "x"));
}
