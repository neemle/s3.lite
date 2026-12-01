use super::*;

#[test]
fn the_sts_namespace_is_added_once_and_absent_from_ordinary_s3_responses() {
    let namespace = "https://sts.amazonaws.com/doc/2011-06-15/";
    let without = "<AssumeRoleResponse><AssumeRoleResult/></AssumeRoleResponse>";
    let with = format!("<AssumeRoleResponse xmlns=\"{namespace}\"><AssumeRoleResult/></AssumeRoleResponse>");
    assert_eq!(add_stsxmlns(without), with);
    assert!(matches!(add_stsxmlns(&with), std::borrow::Cow::Borrowed(_)));
    for unrelated in ["<ListBucketResult/>", ""] {
        assert_eq!(add_stsxmlns(unrelated), unrelated);
    }
}
