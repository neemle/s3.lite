use super::*;

#[test]
fn a_digest_that_differs_names_the_configuration() {
    let error = check_erasure_digests(&[([4, 2], 1)]).unwrap_err().to_string();
    assert!(error.contains("[d:4,p:2]") && error.contains("want 0x1"), "{error}");
}

#[test]
fn a_configuration_without_data_shards_cannot_be_tested() {
    assert!(check_erasure_digests(&[([0, 2], 0)]).is_err());
}

#[test]
fn the_digests_of_the_table_are_the_ones_the_coder_produces() {
    check_erasure_digests(SELF_TEST_WANT).unwrap();
}
