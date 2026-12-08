//! The types of values by name, and the values that the reference formats in its own way.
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
fn numbers_are_written_as_reference_writes_them() {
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
fn values_marshal_as_json_the_way_reference_does() {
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

#[test]
fn comparisons_infer_untyped_columns_and_keep_the_inferred_values() {
    let mut left = from_bytes(b" 007 ".to_vec());
    let mut right = from_bytes(b"12".to_vec());
    assert!(left.compare_cmp(CmpOp::Lt, &mut right).unwrap());
    assert_eq!((left.to_int(), right.to_int()), (Some(7), Some(12)));

    let mut left = from_int(4);
    let mut right = from_bytes(b"2.75".to_vec());
    assert!(left.compare_cmp(CmpOp::Gt, &mut right).unwrap());
    assert_eq!(right.to_float(), Some(2.75));

    let mut left = from_bytes(b"1.25".to_vec());
    let mut right = from_bytes(b"1.5".to_vec());
    assert!(left.compare_cmp(CmpOp::Lt, &mut right).unwrap());
    assert_eq!((left.to_float(), right.to_float()), (Some(1.25), Some(1.5)));

    let mut left = from_bytes(b" FALSE ".to_vec());
    let mut right = from_bytes(b"t".to_vec());
    assert!(left.compare_cmp(CmpOp::Ineq, &mut right).unwrap());
    assert_eq!((left.to_bool(), right.to_bool()), (Some(false), Some(true)));
    let mut left = from_bytes(b"1".to_vec());
    assert!(left.compare_cmp(CmpOp::Eq, &mut from_bool(true)).unwrap());
    assert_eq!(left.to_bool(), Some(true));

    let mut left = from_bytes(b"12x".to_vec());
    let mut right = from_bytes(b"9x".to_vec());
    assert!(left.compare_cmp(CmpOp::Lt, &mut right).unwrap());
    assert_eq!(left.to_string().as_deref(), Some("12x"));
    assert!(right.compare_cmp(CmpOp::Eq, &mut from_string("9x")).unwrap());

    assert!(
        from_bytes(b"n/a".to_vec())
            .compare_cmp(CmpOp::Eq, &mut from_float(1.5))
            .unwrap_err()
            .to_string()
            .contains("to a number")
    );
    assert!(
        from_bytes(b"yes".to_vec())
            .compare_cmp(CmpOp::Eq, &mut from_bool(true))
            .unwrap_err()
            .to_string()
            .contains("to a boolean")
    );
    assert!(
        from_bytes(b"1".to_vec())
            .compare_cmp(CmpOp::Eq, &mut from_null())
            .unwrap_err()
            .to_string()
            .contains("different types")
    );
}

#[test]
fn ordered_comparisons_work_for_numbers_strings_and_timestamps() {
    let early = parse_sql_timestamp("2024-06-01T00:00:00Z").unwrap();
    let late = parse_sql_timestamp("2024-07-01T00:00:00Z").unwrap();
    let pairs = [
        (from_int(2), from_int(3)),
        (from_float(2.5), from_int(3)),
        (from_string("a"), from_string("b")),
        (from_timestamp(early), from_timestamp(late)),
    ];
    for (mut left, mut right) in pairs {
        for (operator, expected) in [
            (CmpOp::Lt, true),
            (CmpOp::Lte, true),
            (CmpOp::Gt, false),
            (CmpOp::Gte, false),
            (CmpOp::Eq, false),
            (CmpOp::Ineq, true),
        ] {
            assert_eq!(left.compare_cmp(operator, &mut right).unwrap(), expected);
        }
        let mut same = left.clone();
        assert!(left.compare_cmp(CmpOp::Eq, &mut same).unwrap());
    }
    assert!(!from_int(1).compare_cmp(CmpOp::Eq, &mut from_string("1")).unwrap());
    assert!(from_int(1).compare_cmp(CmpOp::Ineq, &mut from_string("1")).unwrap());
    assert!(from_int(1).compare_cmp(CmpOp::Lt, &mut from_string("1")).is_err());
    assert!(from_bool(false).compare_cmp(CmpOp::Lt, &mut from_bool(true)).is_err());
}

#[test]
fn null_and_missing_have_distinct_is_checks_and_arrays_compare_their_values() {
    assert!(
        from_missing()
            .compare_op(CompareOperator::Is, &mut from_null())
            .unwrap()
    );
    assert!(
        !from_null()
            .compare_op(CompareOperator::Is, &mut from_missing())
            .unwrap()
    );
    assert!(
        from_null()
            .compare_op(CompareOperator::IsNot, &mut from_missing())
            .unwrap()
    );
    assert!(from_int(7).compare_op(CompareOperator::Is, &mut from_int(7)).unwrap());
    assert!(
        from_int(7)
            .compare_op(CompareOperator::IsNot, &mut from_int(8))
            .unwrap()
    );
    assert!(
        from_int(7)
            .compare_op(CompareOperator::Cmp(CmpOp::Eq), &mut from_int(7))
            .unwrap()
    );
    assert!(
        from_int(7)
            .compare_op(CompareOperator::NotEqualAngle, &mut from_int(8))
            .is_err()
    );
    assert!(from_null().compare_cmp(CmpOp::Eq, &mut from_null()).unwrap());
    assert!(!from_missing().compare_cmp(CmpOp::Eq, &mut from_int(0)).unwrap());
    assert!(from_missing().compare_cmp(CmpOp::Eq, &mut from_missing()).unwrap());

    let array = || from_array(vec![*from_int(2), *from_string("same")]);
    let mut different = from_array(vec![*from_int(3), *from_string("same")]);
    let mut shorter = from_array(vec![*from_int(2)]);
    assert!(array().compare_cmp(CmpOp::Eq, &mut array()).unwrap());
    assert!(!array().compare_cmp(CmpOp::Eq, &mut different).unwrap());
    assert!(!array().compare_cmp(CmpOp::Eq, &mut shorter).unwrap());
    assert!(array().compare_cmp(CmpOp::Ineq, &mut different).unwrap());
    assert!(!array().compare_cmp(CmpOp::Ineq, &mut array()).unwrap());
    assert!(array().compare_cmp(CmpOp::Lt, &mut array()).is_err());
}

#[test]
fn arithmetic_preserves_integer_and_mixed_float_results_and_reports_zero_division() {
    for (operator, integer, float) in [
        (ArithOp::Plus, 11, 11.5),
        (ArithOp::Minus, 5, 5.5),
        (ArithOp::Multiply, 24, 25.5),
        (ArithOp::Divide, 2, 8.5 / 3.0),
        (ArithOp::Modulo, 2, 2.5),
    ] {
        let mut value = from_bytes(b"8".to_vec());
        value.arith_op(operator, &mut from_int(3)).unwrap();
        assert_eq!(value.to_int(), Some(integer));
        let mut value = from_bytes(b"8.5".to_vec());
        value.arith_op(operator, &mut from_int(3)).unwrap();
        assert_eq!(value.to_float(), Some(float));
    }
    let mut largest = from_int(i64::MAX);
    largest.arith_op(ArithOp::Plus, &mut from_int(1)).unwrap();
    assert_eq!(largest.to_int(), Some(i64::MIN));
    for operator in [ArithOp::Divide, ArithOp::Modulo] {
        assert_eq!(
            from_int(3)
                .arith_op(operator, &mut from_int(0))
                .unwrap_err()
                .to_string(),
            "cannot divide by 0"
        );
        assert_eq!(
            from_float(3.5)
                .arith_op(operator, &mut from_float(0.0))
                .unwrap_err()
                .to_string(),
            "cannot divide by 0"
        );
    }
    for (mut value, message) in [
        (from_bytes(b"n/a".to_vec()), "to a number"),
        (from_bool(true), "mismatched types"),
    ] {
        let error = value.arith_op(ArithOp::Plus, &mut from_int(1)).unwrap_err();
        assert_eq!(
            crate::internal::s3select::as_select_error(&error).unwrap().0,
            "InvalidDataType"
        );
        assert!(format!("{error:#}").contains(message));
    }
}

#[test]
fn min_and_max_initialize_from_the_first_value_and_promote_mixed_rows() {
    for (is_max, integer, mixed) in [(true, 8, 8.5), (false, 6, 5.5)] {
        let mut result = from_null();
        result.minmax(&from_int(6), is_max, true);
        assert_eq!(result.to_int(), Some(6));
        result.minmax(&from_int(8), is_max, false);
        assert_eq!(result.to_int(), Some(integer));
        result.minmax(&from_float(mixed), is_max, false);
        assert_eq!(result.to_float(), Some(mixed));
    }
    let mut result = from_null();
    result.minmax(&from_float(1.5), true, true);
    assert_eq!(result.to_float(), Some(1.5));
}

#[test]
fn sql_patterns_and_text_ranges_respect_unicode_and_literal_wildcards() {
    use super::parser::TrimWhere;
    use super::stringfuncs::{eval_sql_like, eval_sql_substring, eval_sql_trim};

    for (text, pattern, expected) in [
        ("a🙂c", "a_c", true),
        ("ab🙂c", "a_c", false),
        ("a_c", "a!_c", true),
        ("a%c", "a!%c", true),
        ("a!c", "a!!c", true),
        ("abc", "%b%", true),
        ("abc", "%z%", false),
        ("abc", "abc%", true),
        ("abc", "abz%", false),
        ("abc", "%bc", true),
        ("", "_", false),
        ("a", "a_", false),
    ] {
        assert_eq!(
            eval_sql_like(text, pattern, '!').unwrap(),
            expected,
            "{text:?} LIKE {pattern:?}"
        );
    }
    for pattern in ["a!", "a!x"] {
        assert_eq!(
            eval_sql_like("abc", pattern, '!').unwrap_err().to_string(),
            "Malformed escape sequence in LIKE clause"
        );
    }

    assert_eq!(eval_sql_substring("a🙂é", 2, Some(1)), "🙂");
    assert_eq!(eval_sql_substring("a🙂é", 0, Some(99)), "a🙂é");
    assert_eq!(eval_sql_substring("a🙂é", 3, None), "é");
    assert_eq!(eval_sql_substring("a🙂é", 4, None), "");
    assert_eq!(eval_sql_trim(None, "", "  body  ").unwrap(), "body");
    assert_eq!(
        eval_sql_trim(Some(TrimWhere::Both), "🙂x", "🙂xbodyx🙂").unwrap(),
        "body"
    );
    assert_eq!(
        eval_sql_trim(Some(TrimWhere::Leading), "🙂x", "🙂xbodyx🙂").unwrap(),
        "bodyx🙂"
    );
    assert_eq!(
        eval_sql_trim(Some(TrimWhere::Trailing), "🙂x", "🙂xbodyx🙂").unwrap(),
        "🙂xbody"
    );
    assert!(eval_sql_trim(Some(TrimWhere::Misspelled), "x", "xbody").is_err());
}
