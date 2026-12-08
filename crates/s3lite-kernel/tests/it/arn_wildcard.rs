use s3lite_kernel::domain::kernel::{arn, wildcard};

#[test]
fn iam_role_arn_string_and_parse_roundtrip() {
    let iam_role_arn = arn::new_iam_role_arn("my-role/x.y_z", "us-east-1").unwrap();
    assert_eq!(iam_role_arn.partition, "s3lite");
    assert_eq!(iam_role_arn.service, "iam");
    assert_eq!(iam_role_arn.resource_type, "role");
    assert_eq!(iam_role_arn.string(), "arn:s3lite:iam:us-east-1::role/my-role/x.y_z");
    assert_eq!(iam_role_arn.to_string(), iam_role_arn.string());
    assert_eq!(arn::parse_text(&iam_role_arn.string()).unwrap(), iam_role_arn);
    // empty region is allowed
    let role_arn = arn::new_iam_role_arn("r", "").unwrap();
    assert_eq!(role_arn.string(), "arn:s3lite:iam:::role/r");
    assert_eq!(arn::parse_text("arn:s3lite:iam:::role/r").unwrap(), role_arn);
}

#[test]
fn new_arn_rejects_ids_not_ending_in_the_valid_alphabet() {
    // the regexp is anchored at the end only, so the last character decides
    assert!(arn::new_iam_role_arn("ok", "").is_ok());
    assert!(arn::new_iam_role_arn("has space ok", "").is_ok());
    let error = arn::new_iam_role_arn("bad id!", "").unwrap_err();
    assert_eq!(error.to_string(), "invalid resource ID: bad id!");
    assert_eq!(arn::new_iam_role_arn("", "").unwrap_err().to_string(), "invalid resource ID: ");
}

#[test]
fn parse_reports_the_first_bad_field() {
    let cases = [
        ("", "invalid ARN string format"),
        ("arn:s3lite:iam:us:role", "invalid ARN string format"),
        ("arn:s3lite:iam:us::role/x:extra", "invalid ARN string format"),
        ("urn:aws:iam:us::role/x", "invalid ARN string format"),
        ("arn:aws:iam:us::role/x", "invalid ARN - bad partition field"),
        ("arn:s3lite:s3:us::role/x", "invalid ARN - bad service field"),
        ("arn:s3lite:iam:us:123:role/x", "invalid ARN - unsupported account-id field"),
        ("arn:s3lite:iam:us::role", "invalid ARN - resource does not contain a \"/\""),
        ("arn:s3lite:iam:us::user/x", "invalid ARN: resource type is invalid"),
        ("arn:s3lite:iam:us::role/bad!", "invalid resource ID: bad!"),
    ];
    for (input, want) in cases {
        assert_eq!(arn::parse_text(input).unwrap_err().to_string(), want, "{input:?}");
    }
}

#[test]
fn parse_keeps_slashes_inside_the_resource_id() {
    let parsed = arn::parse_text("arn:s3lite:iam:eu::role/a/b/c").unwrap();
    assert_eq!(parsed.resource_id, "a/b/c");
    assert_eq!(parsed.region, "eu");
}

#[test]
fn wildcard_match_basics() {
    use wildcard::match_;
    assert!(match_("", ""));
    assert!(!match_("", "a"));
    assert!(match_("*", ""));
    assert!(match_("*", "anything/at/all"));
    assert!(match_("a*", "a"));
    assert!(match_("a*", "abc"));
    assert!(!match_("a*", "ba"));
    assert!(match_("*c", "abc"));
    assert!(!match_("*c", "abd"));
    assert!(match_("a*c", "abbbc"));
    assert!(match_("a*b*c", "aXXbYYc"));
    assert!(!match_("a*b*c", "aXXbYY"));
    assert!(match_("a?c", "abc"));
    assert!(!match_("a?c", "ac"));
    assert!(!match_("a?c", "abbc"));
    assert!(match_("a**b", "axxb"));
    assert!(match_("bucket/*/obj", "bucket/dir/sub/obj"));
    assert!(!match_("exact", "exact2"));
}

#[test]
fn wildcard_reference_table_cases() {
    use wildcard::{match_, match_simple};
    assert!(!match_("a?", "a"));
    assert!(!match_("my-bucket/mnop*?", "my-bucket/mnop"));
    assert!(match_("my-bucket/mnop*?and", "my-bucket/mnopqand"));
    assert!(match_("my-bucket/mnop*?and?", "my-bucket/mnopqanda"));
    assert!(!match_("my-bucket/abc????", "my-bucket/abcde"));
    assert!(match_("my-bucket/In*/Ka*/Ban", "my-bucket/India/State1/State2/Karnataka/Area1/Area2/Area3/Ban"));
    // MatchSimple lets a trailing '?' run out of input and keeps '*?' tails working
    assert!(match_simple("a?", "a"));
    assert!(match_simple("a?b", "a"));
    assert!(match_simple("a*?b", "aXb"));
    assert!(match_simple("*", "x"));
    assert!(match_simple("", ""));
    assert!(!match_simple("", "x"));
    assert!(!match_simple("abc", "abd"));
    // '?' consumes one byte, not one character
    assert!(!match_("?", "é"));
    assert!(match_("??", "é"));
}

#[test]
fn wildcard_has() {
    assert!(wildcard::has("a*"));
    assert!(wildcard::has("?"));
    assert!(!wildcard::has("plain/path"));
    assert!(!wildcard::has(""));
}

#[test]
fn wildcard_prefix_matching() {
    use wildcard::match_as_pattern_prefix as prefix_match;
    assert!(prefix_match("abc*", "ab"));
    assert!(prefix_match("abc*", "abcdef"), "a star accepts anything after it");
    assert!(prefix_match("abc", "abc"));
    assert!(prefix_match("abc", ""));
    assert!(!prefix_match("abc", "abd"));
    assert!(!prefix_match("abc", "abcd"), "text longer than a star-less pattern");
    assert!(prefix_match("a?c", "aXc"));
    assert!(prefix_match("a?c", "aX"));
    assert!(!prefix_match("a?c", "aXd"));
    assert!(prefix_match("", ""));
    assert!(!prefix_match("", "x"));
}
