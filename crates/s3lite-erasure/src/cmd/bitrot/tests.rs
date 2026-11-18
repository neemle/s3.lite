use super::*;

#[test]
fn a_checksum_that_differs_is_reported_with_both_values_and_stops_the_start_up() {
    let mut table = BITROT_SELF_TEST_SUMS.to_vec();
    table.push((SHA256, "00"));
    let error = check_bitrot_sums(&table).unwrap_err().to_string();
    assert!(error.contains("selftest checksum mismatch") && error.contains("want 00"), "{error}");
}

#[test]
fn a_checksum_that_is_not_hex_is_reported() {
    let error = check_bitrot_sums(&[(SHA256, "zz")]).unwrap_err().to_string();
    assert!(error.contains("failed to decode") && error.contains("zz"), "{error}");
}

#[test]
fn the_checksums_of_the_table_are_the_ones_the_algorithms_compute() {
    check_bitrot_sums(&BITROT_SELF_TEST_SUMS).unwrap();
}
