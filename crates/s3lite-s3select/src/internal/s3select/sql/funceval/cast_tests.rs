use s3lite_time::Timestamp;

use super::err_handle::{float_cast, handle_utc_now, int_cast, nullif};
use super::string_cast::{bool_cast, string_cast, timestamp_cast};
use crate::internal::s3select::sql::{
    from_array, from_bool, from_bytes, from_float, from_int, from_null, from_string, from_timestamp,
    parse_sql_timestamp,
};

#[test]
fn numerical_casts_accept_padded_csv_fields_and_truncate_the_fraction_for_integers() {
    let padded = from_bytes(b"   -12.75 ".to_vec());
    assert_eq!(int_cast(&padded).unwrap(), -12);
    assert_eq!(float_cast(&padded).unwrap(), -12.75);
    let number = from_float(4.75);
    assert_eq!(int_cast(&number).unwrap(), 4);
    assert_eq!(int_cast(&from_bytes(b" 14 ".to_vec())).unwrap(), 14);
    assert_eq!(int_cast(&from_int(14)).unwrap(), 14);
    assert_eq!(int_cast(&from_string(" 14.5 ")).unwrap(), 14);
    assert_eq!(float_cast(&from_string(" 14.5 ")).unwrap(), 14.5);
    assert_eq!(float_cast(&number).unwrap(), 4.75);
    assert_eq!(float_cast(&from_int(8)).unwrap(), 8.0);
    let invalid = from_bytes(b"SKU-8".to_vec());
    assert!(int_cast(&invalid).unwrap_err().to_string().contains("as int"));
    assert!(float_cast(&invalid).unwrap_err().to_string().contains("as float"));
    assert!(float_cast(&from_bool(true)).unwrap_err().to_string().contains("BOOL"));
}

#[test]
fn bool_and_timestamp_casts_preserve_typed_values_and_accept_csv_text() {
    assert!(bool_cast(&from_bool(true)).unwrap());
    assert!(!bool_cast(&from_bytes(b"False".to_vec())).unwrap());
    assert!(bool_cast(&from_string("yes")).is_err());
    assert!(bool_cast(&from_int(1)).is_err());

    let timestamp = parse_sql_timestamp("2025-05-06T07:08:09+02:00").unwrap();
    assert_eq!(timestamp_cast(&from_timestamp(timestamp)).unwrap(), timestamp);
    assert_eq!(
        timestamp_cast(&from_string("2025-05-06T07:08:09+02:00")).unwrap(),
        timestamp
    );
    assert_eq!(
        timestamp_cast(&from_bytes(b"2025-05-06T07:08:09+02:00".to_vec())).unwrap(),
        timestamp
    );
    assert!(timestamp_cast(&from_bool(false)).is_err());
}

#[test]
fn string_cast_uses_the_text_of_supported_scalar_types() {
    for (value, rendered) in [
        (from_float(-0.125), "-0.125"),
        (from_int(-9), "-9"),
        (from_string("A-1"), "A-1"),
        (from_bytes(b"A-2".to_vec()), "A-2"),
        (from_bool(false), "false"),
        (from_null(), "NULL"),
    ] {
        assert_eq!(string_cast(&value).unwrap(), rendered);
    }
    assert!(
        string_cast(&from_array(vec![*from_int(1)]))
            .unwrap_err()
            .to_string()
            .contains("ARRAY")
    );
}

#[test]
fn nullif_propagates_inference_errors_in_csv_comparisons() {
    let value = nullif(from_null(), from_string("available")).unwrap();
    assert!(value.is_null());
    let value = nullif(from_string("available"), from_null()).unwrap();
    assert_eq!(value.to_string().as_deref(), Some("available"));
    let error = nullif(from_bytes(b"unavailable".to_vec()), from_int(5)).unwrap_err();
    assert!(error.to_string().contains("to a number"), "{error:#}");
}

#[test]
fn utc_now_returns_a_current_value_with_a_utc_offset() {
    let before = Timestamp::now().fixed_offset();
    let value = handle_utc_now().unwrap().to_timestamp().unwrap();
    let after = Timestamp::now().fixed_offset();
    assert!((before..=after).contains(&value));
    assert_eq!(value.offset().local_minus_utc(), 0);
}
