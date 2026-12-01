use super::decode_dn;

#[test]
fn display_dn_keeps_a_trailing_space_only_when_it_is_escaped() {
    assert_eq!(decode_dn(r"cn=Archive\\ ").unwrap(), r"cn=Archive\");
    assert_eq!(decode_dn(r"cn=Archive\\\ ").unwrap(), r"cn=Archive\ ");
}
