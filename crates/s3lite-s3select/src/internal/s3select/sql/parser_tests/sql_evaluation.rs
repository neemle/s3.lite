use super::*;

pub(super) fn evaluate_in_memory(statement: &str, input: &dyn Record) -> anyhow::Result<Option<serde_json::Value>> {
    let mut query = parse_select_statement(statement)?;
    let output = Box::new(crate::internal::s3select::json::Record::default());
    let row = query.evaluate(input, output)?;
    row.map(|row| {
        let mut bytes = Vec::new();
        row.write_json(&mut bytes);
        Ok(serde_json::from_slice(&bytes)?)
    })
    .transpose()
}

#[test]
fn evaluating_casts_on_a_csv_row_preserves_the_target_types() {
    let input = crate::internal::s3select::csv::Record {
        csv_record: [" 42.75 ", "TrUe", "2020-01-02T03:04:05Z", "2.25", "007"]
            .map(str::to_string)
            .to_vec(),
        ..Default::default()
    };
    let row = evaluate_in_memory(
        "select cast(s._1 as int) as whole, cast(s._2 as bool) as flag, \
         cast(s._3 as timestamp) as moment, cast(s._4 as float) as ratio, \
         cast(s._5 as string) as label, cast(2.9 as int) as truncated, \
         cast(true as string) as truth, cast(null as string) as absent from s3object s where s._5 = 7",
        &input,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        row,
        serde_json::json!({ "whole": 42, "flag": true, "moment": "2020-01-02T03:04:05Z", "ratio": 2.25, "label": "007", "truncated": 2, "truth": "true", "absent": "NULL" })
    );
    assert!(
        evaluate_in_memory("select cast(s._1 as int) from s3object s where s._5 = 8", &input)
            .unwrap()
            .is_none()
    );
}

#[test]
fn evaluated_text_functions_handle_unicode_and_keep_null_defaults() {
    let input = crate::internal::s3select::json::Record::default();
    let row = evaluate_in_memory(
        "select CHAR_LENGTH('a🙂é') as letters, UPPER('météo') as caps, LOWER('CAFÉ') as lower_text, \
         SUBSTRING('a🙂é' FROM 2 FOR 1) as fragment, TRIM(LEADING 'x' FROM 'xxbodyxx') as trimmed, \
         COALESCE(NULL, 'backup') as fallback, COALESCE(NULL, NULL) as absent, NULLIF('left', 'right') as kept from s3object",
        &input,
    ).unwrap().unwrap();
    assert_eq!(
        row,
        serde_json::json!({ "letters":3, "caps":"MÉTÉO", "lower_text":"café", "fragment":"🙂", "trimmed":"bodyxx", "fallback":"backup", "absent":null, "kept":"left" })
    );
}

#[test]
fn the_evaluator_reports_typed_argument_errors_and_failed_casts() {
    let input = crate::internal::s3select::json::Record::default();
    for (expression, detail) in [
        ("CHAR_LENGTH(7)", "expects a string argument"),
        ("LOWER(7)", "expects a string argument"),
        ("UPPER(7)", "expects a string argument"),
        ("SUBSTRING(1 FROM 1)", "Incorrect argument type"),
        ("SUBSTRING('abc' FROM 'first')", "Incorrect type for start index"),
        ("SUBSTRING('abc' FROM 1 FOR 'two')", "Incorrect type for length"),
        ("SUBSTRING('abc' FROM 1 FOR -1)", "Negative length argument"),
    ] {
        let error = evaluate_in_memory(&format!("select {expression} from s3object"), &input).unwrap_err();
        assert_eq!(
            as_select_error(&error).unwrap().0,
            "IncorrectSqlFunctionArgumentType",
            "{expression}"
        );
        assert!(format!("{error:#}").contains(detail), "{expression}: {error:#}");
    }
    for (expression, detail) in [
        ("cast('bad' as int)", "could not parse as int"),
        ("cast('bad' as float)", "could not parse as float"),
        ("cast('unknown' as bool)", "cannot cast to Bool"),
        ("cast(true as int)", "Cannot cast from BOOL to INT"),
        ("cast(true as float)", "Cannot cast from BOOL to FLOAT"),
        ("cast(1 as timestamp)", "cannot cast INT to Timestamp"),
        ("cast(1 as decimal)", "This cast not yet implemented"),
        ("TRIM(BOTH 2 FROM 'hi')", "TRIM() received a non-string argument"),
        ("DATE_ADD(YEAR, 'two', '2020T')", "QUANTITY must be a numeric argument"),
        ("DATE_ADD(DAY, 1, 2)", "DATE_ADD() expects a timestamp"),
        (
            "DATE_DIFF(DAY, 1, '2020T')",
            "DATE_DIFF() expects two timestamp arguments",
        ),
        (
            "DATE_DIFF(DAY, '2020T', 1)",
            "DATE_DIFF() expects two timestamp arguments",
        ),
        ("EXTRACT(YEAR FROM 1)", "Expected a timestamp argument"),
    ] {
        let error = evaluate_in_memory(&format!("select {expression} from s3object"), &input).unwrap_err();
        assert!(format!("{error:#}").contains(detail), "{expression}: {error:#}");
    }
}

#[test]
fn fixed_date_expressions_normalize_calendar_dates_and_respect_zones() {
    let input = crate::internal::s3select::json::Record::default();
    let row = evaluate_in_memory(
        "select DATE_ADD(MONTH, 1, '2020-01-31T') as shifted, \
         DATE_ADD(HOUR, 1, '2020-01-02T03:04Z') as later, \
         DATE_DIFF(YEAR, '2018-06-01T', '2020-05-31T') as completed_years, \
         DATE_DIFF(MONTH, '2018-06-01T', '2020-05-31T') as calendar_months, \
         DATE_DIFF(SECOND, '2024-01-01T01:00:00Z', '2024-01-01T00:59:00Z') as seconds_back, \
         EXTRACT(TIMEZONE_HOUR FROM '2024-01-02T01:02:03+05:30') as zone_hours, \
         EXTRACT(TIMEZONE_MINUTE FROM '2024-01-02T01:02:03-08:15') as zone_minutes from s3object",
        &input,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        row,
        serde_json::json!({ "shifted": "2020-03-02T", "later": "2020-01-02T04:04Z", "completed_years": 1, "calendar_months": 23, "seconds_back": -60, "zone_hours": 5, "zone_minutes": -15 })
    );
}

#[test]
fn fixed_temporal_arithmetic_distinguishes_calendar_and_elapsed_units() {
    use super::super::parser::{ExtractPart, TimePart};
    use super::super::timestampfuncs::{date_add, date_diff, extract};

    let start = parse_sql_timestamp("2020-02-29T03:04:05Z").unwrap();
    for (part, amount, expected) in [
        (TimePart::Year, 1.0, "2021-03-01T03:04:05Z"),
        (TimePart::Day, 2.0, "2020-03-02T03:04:05Z"),
        (TimePart::Minute, 90.0, "2020-02-29T04:34:05Z"),
        (TimePart::Second, 30.0, "2020-02-29T03:04:35Z"),
    ] {
        assert_eq!(
            date_add(part, amount, start).unwrap().to_timestamp().unwrap(),
            parse_sql_timestamp(expected).unwrap()
        );
    }
    assert!(
        date_add(TimePart::Second, i64::MAX as f64, start)
            .unwrap_err()
            .to_string()
            .contains("out of the range")
    );
    let end = parse_sql_timestamp("2020-03-02T04:04:05Z").unwrap();
    for (part, expected) in [(TimePart::Day, 2), (TimePart::Hour, 49), (TimePart::Minute, 2940)] {
        assert_eq!(date_diff(part, start, end).to_int(), Some(expected));
        assert_eq!(date_diff(part, end, start).to_int(), Some(-expected));
    }
    for (part, expected) in [
        (TimePart::Year, 2020),
        (TimePart::Month, 2),
        (TimePart::Day, 29),
        (TimePart::Hour, 3),
        (TimePart::Minute, 4),
        (TimePart::Second, 5),
    ] {
        let value = extract(ExtractPart::Part(part), start);
        assert_eq!(value.to_int(), Some(expected));
    }
}
