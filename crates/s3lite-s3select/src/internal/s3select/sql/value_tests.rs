//! The types of values by name, and the values that Go formats in its own way.
use super::*;

#[test]
fn every_type_of_value_has_its_name() {
    let time = parse_sql_timestamp("2020-01-02T03:04:05Z").unwrap();
    for (value, name) in [
        (from_null(), "NULL"),
        (from_bool(true), "BOOL"),
        (from_string("a"), "STRING"),
        (from_int(1), "INT"),
        (from_float(1.5), "FLOAT"),
        (from_timestamp(time), "TIMESTAMP"),
        (from_bytes(b"a".to_vec()), "BYTES"),
        (from_array(vec![*from_int(1)]), "ARRAY"),
        (from_missing(), "MISSING"),
    ] {
        assert_eq!(value.get_type_string(), name);
    }
}

#[test]
fn numbers_are_written_as_go_writes_them() {
    for (number, text) in [
        (f64::NAN, "NaN"),
        (f64::INFINITY, "+Inf"),
        (f64::NEG_INFINITY, "-Inf"),
        (0.0, "0"),
        (-0.0, "-0"),
        (1.5, "1.5"),
        (100000.0, "100000"),
        (1234567.0, "1.234567e+06"),
        (0.0001, "0.0001"),
        (0.00001, "1e-05"),
        (-2.5e-7, "-2.5e-07"),
        (123456789.0, "1.23456789e+08"),
    ] {
        assert_eq!(format_float_g(number), text);
    }
}

#[test]
fn values_marshal_as_json_the_way_go_does() {
    let time = parse_sql_timestamp("2020-01-02T03:04:05Z").unwrap();
    for (value, text) in [
        (from_null(), "null"),
        (from_bool(false), "false"),
        (from_string("<a&b>"), "\"\\u003ca\\u0026b\\u003e\""),
        (from_int(-3), "-3"),
        (from_float(1.5), "1.5"),
        (from_timestamp(time), "\"2020-01-02T03:04:05Z\""),
        (from_bytes(b"raw".to_vec()), "raw"),
        (from_missing(), "{}"),
    ] {
        assert_eq!(String::from_utf8(value.marshal_json().unwrap()).unwrap(), text);
    }
    for (number, text) in [(f64::NAN, "NaN"), (f64::INFINITY, "+Inf"), (f64::NEG_INFINITY, "-Inf")] {
        assert_eq!(from_float(number).marshal_json().unwrap_err().to_string(), format!("json: unsupported value: {text}"));
    }
}
