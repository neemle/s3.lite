use super::*;
use crate::internal::s3select::sql::parse_sql_timestamp;

fn untyped(text: &str) -> Box<Value> {
    from_bytes(text.as_bytes().to_vec())
}

#[test]
fn csv_values_take_the_first_type_both_operands_can_share() {
    let pairs = [
        ("008", "9", from_int(8), from_int(9)),
        ("4", "1.25", from_float(4.0), from_float(1.25)),
        ("true", "false", from_bool(true), from_bool(false)),
        ("SKU-8", "SKU-9", from_string("SKU-8"), from_string("SKU-9")),
    ];
    for (left, right, want_left, want_right) in pairs {
        let (mut first, mut second) = (untyped(left), untyped(right));
        infer_types_for_cmp(&mut first, &mut second).unwrap();
        assert_eq!((first, second), (want_left, want_right), "{left} and {right}");
    }
}

#[test]
fn a_typed_operand_coerces_its_csv_peer_and_reports_invalid_conversions() {
    let mut ready = from_bool(true);
    let mut from_csv = untyped("false");
    infer_types_for_cmp(&mut ready, &mut from_csv).unwrap();
    assert_eq!(from_csv.to_bool(), Some(false));
    let mut from_csv = untyped("down");
    let error = infer_types_for_cmp(&mut ready, &mut from_csv).unwrap_err();
    assert!(error.to_string().contains("to a boolean"), "{error:#}");

    let mut fixed = from_float(3.5);
    let mut from_csv = untyped("1.25");
    infer_types_for_cmp(&mut from_csv, &mut fixed).unwrap();
    assert_eq!(from_csv.to_float(), Some(1.25));

    let mut fixed = from_string("004");
    let mut from_csv = untyped("004");
    infer_types_for_cmp(&mut from_csv, &mut fixed).unwrap();
    assert!(from_csv.equals(&fixed));
    assert!(!from_int(4).equals(&fixed));
}

#[test]
fn array_values_preserve_element_types_and_timestamps_when_marshaled() {
    let time = parse_sql_timestamp("2026-02-03T04:05:06Z").unwrap();
    let value = from_array(vec![
        *from_int(8),
        *from_bool(false),
        *from_null(),
        *from_timestamp(time),
    ]);
    let expected = br#"[8,false,null,"2026-02-03T04:05:06Z"]"#;
    assert_eq!(value.marshal_json().unwrap(), expected);
    assert_eq!(value.csv_string().as_bytes(), expected);
    assert_eq!(from_bool(false).csv_string(), "false");
    let non_finite = from_array(vec![*from_float(f64::INFINITY)]);
    assert!(non_finite.marshal_json().unwrap_err().to_string().contains("+Inf"));
    assert_eq!(non_finite.csv_string(), "[]");
}

#[test]
fn csv_scalar_formats_keep_empty_unknown_fields_and_typed_numbers_and_dates() {
    let timestamp = parse_sql_timestamp("2026-04-11T00:00:00+02:00").unwrap();
    let minute = parse_sql_timestamp("2026-04-11T00:01Z").unwrap();
    for (value, expected) in [
        (from_null(), ""),
        (from_missing(), ""),
        (from_bool(true), "true"),
        (from_float(1.25), "1.25"),
        (from_timestamp(timestamp), "2026-04-11T00:00+02:00"),
        (from_timestamp(minute), "2026-04-11T00:01Z"),
        (untyped("10"), "10"),
    ] {
        assert_eq!(value.csv_string(), expected);
    }
}

#[test]
fn comparison_inference_uses_timestamps_and_incorrect_shapes_report_type_errors() {
    use super::infer_compare::infer_type_as_timestamp;

    let timestamp = parse_sql_timestamp("2026-04-11T00:00:00Z").unwrap();
    let mut column = untyped("2026-04-11T00:00:00Z");
    infer_type_as_timestamp(&mut column).unwrap();
    assert_eq!(column.to_timestamp(), Some(timestamp));
    let mut label = untyped("C-3");
    infer_type_as_string(&mut label);
    assert_eq!(label.to_string().as_deref(), Some("C-3"));

    let mut items = from_array(vec![*from_int(1), *from_int(9)]);
    let mut peers = from_array(vec![*from_int(1), *from_int(8)]);
    assert!(!items.compare_cmp(CmpOp::Eq, &mut peers).unwrap());
    let mut items = peers.clone();
    assert!(!items.compare_cmp(CmpOp::Ineq, &mut peers).unwrap());
    let mut short = from_array(vec![*from_int(1)]);
    let mut long = from_array(vec![*from_int(1), *from_int(8)]);
    let error = short.compare_cmp(CmpOp::Ineq, &mut long).unwrap_err();
    assert!(error.is::<crate::internal::s3select::RuntimeFault>(), "{error:#}");
}

#[test]
fn typed_comparison_and_arithmetic_handle_mismatched_values_in_either_position() {
    let mut quantity = from_int(14);
    assert!(quantity.compare_op(CompareOperator::IsNot, &mut from_int(8)).unwrap());
    assert!(!quantity.compare_op(CompareOperator::Is, &mut from_null()).unwrap());
    assert!(from_null().compare_op(CompareOperator::Is, &mut from_null()).unwrap());
    assert!(!quantity.compare_cmp(CmpOp::Eq, &mut from_null()).unwrap());
    assert!(!from_null().compare_cmp(CmpOp::Eq, &mut quantity).unwrap());
    assert!(!quantity.compare_cmp(CmpOp::Eq, &mut from_missing()).unwrap());
    assert!(!from_missing().compare_cmp(CmpOp::Eq, &mut quantity).unwrap());
    assert!(quantity.compare_op(CompareOperator::Is, &mut from_int(14)).unwrap());
    assert!(from_float(1.5).arith_op(ArithOp::Plus, &mut from_bool(true)).is_err());
    assert!(
        from_int(14)
            .arith_op(ArithOp::Plus, &mut untyped("unavailable"))
            .is_err()
    );
    let mut fractional = from_float(2.5);
    fractional.negate();
    assert_eq!(fractional.to_float(), Some(-2.5));
}

#[test]
fn array_comparisons_report_invalid_csv_to_json_element_coercions() {
    for operation in [CmpOp::Eq, CmpOp::Ineq] {
        let mut actual = from_array(vec![*untyped("offline")]);
        let mut expected = from_array(vec![*from_int(14)]);
        let error = actual.compare_cmp(operation, &mut expected).unwrap_err();
        assert!(error.to_string().contains("to a number"), "{error:#}");
    }
}
