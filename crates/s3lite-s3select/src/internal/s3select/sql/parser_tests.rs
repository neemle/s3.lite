//! The SQL parser against the REAL Go `sql.ParseSelectStatement` (participle v0.7.1 grammar plus analysis, 2791 valid,
//! malformed and mutated queries run by `scripts/gen_go_sqlparse.sh`, tests/fixtures/reference_sqlparse/gen/main.go ->
//! cases.json): the same verdict, the same S3 error code and the same error message for every one of them; and malformed
//! queries never panic.
use super::*;
use crate::internal::s3select::as_select_error;
use s3lite_testkit::catch_panic;

const FIXTURE: &str = include_str!("../../../../tests/fixtures/reference_sqlparse/cases.json");

/// (ok, S3 error code, error message)
fn verdict(query: &str) -> (bool, String, String) {
    match parse_select_statement(query) {
        Ok(_) => (true, String::new(), String::new()),
        Err(error) => match as_select_error(&error) {
            Some((code, message, _)) => (false, code, message),
            None => (false, "?".to_string(), error.to_string()),
        },
    }
}

#[test]
fn parse_select_statement_matches_the_reference() {
    let cases: Vec<serde_json::Value> = serde_json::from_str(FIXTURE).unwrap();
    assert!(cases.len() > 2000);
    let mut bad = Vec::new();
    for case in &cases {
        let query = case["q"].as_str().unwrap();
        let want_ok = case["ok"].as_bool().unwrap();
        let want_code = case["code"].as_str().unwrap_or("");
        let want_message = case["msg"].as_str().unwrap_or("");
        let (ok, code, message) = verdict(query);
        if ok != want_ok || code != want_code || message != want_message {
            bad.push(format!("{query:?}\n   go   : ok={want_ok} {want_code} {want_message}\n   rust : ok={ok} {code} {message}"));
        }
    }
    let shown: Vec<_> = bad.iter().take(25).cloned().collect();
    assert!(bad.is_empty(), "{} of {} queries differ from Go:\n{}", bad.len(), cases.len(), shown.join("\n"));
}

/// xorshift64: a deterministic stream for the mutation test.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn mutate(source: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut mutated = source.to_vec();
    for _ in 0..1 + rng.next() % 4 {
        let at = (rng.next() as usize) % mutated.len().max(1);
        match rng.next() % 4 {
            0 if !mutated.is_empty() => mutated[at] = rng.next() as u8,
            1 if !mutated.is_empty() => {
                mutated.remove(at);
            }
            2 => mutated.insert(at.min(mutated.len()), rng.next() as u8),
            _ => mutated.truncate(at),
        }
    }
    mutated
}

const BAD_SQL: &[&str] = &[
    "", " ", ";", "select", "select *", "select * from", "select * from s3object where", "select ( from s3object",
    "select * from s3object where a = 'unterminated", "select * from s3object where a = \"unterminated",
    "select * from s3object limit -1", "select * from s3object limit 99999999999999999999999",
    "select cast(a as) from s3object", "select a from s3object s join s3object t", "select a b c d from s3object",
    "select * from s3object where a in ()", "select * from s3object where a between 1", "select \u{0} from s3object",
    "select \u{feff}* from s3object", "select * from s3object where a like 'x' escape ''",
    "select substring(a from 0 for -1) from s3object",
    "select * from s3object where a = 1e999999999", "select * from s3object where a = 99999999999999999999999999999999",
    "select date_add(year, 99999999999, a) from s3object", "select to_timestamp('x') from s3object",
    "select utcnow() - from s3object", "select * from s3object[*].a[*][*]", "select s._1._2._3 from s3object s",
];

#[test]
fn the_sql_parser_rejects_garbage_without_panicking() {
    for query in BAD_SQL {
        let outcome = catch_panic(|| parse_select_statement(query).is_ok());
        assert!(outcome.is_ok(), "{query:?} panicked: {:?}", outcome.err());
    }
}

fn parse_error(query: &str) -> Option<(String, String)> {
    let error = parse_select_statement(query).err()?;
    let (code, message, _) = as_select_error(&error)?;
    Some((code, message))
}

#[test]
fn nesting_at_the_limit_parses_and_beyond_it_is_a_clean_error() {
    let ok = format!("select * from s3object where {}1=1{}", "(".repeat(30), ")".repeat(30));
    assert_eq!(parse_error(&ok), None);
    for depth in [33usize, 100, 5000] {
        let query = format!("select * from s3object where {}1=1{}", "(".repeat(depth), ")".repeat(depth));
        let (code, message) = parse_error(&query).unwrap_or_else(|| panic!("depth {depth} must be rejected"));
        assert_eq!(code, "ParseSelectFailure");
        assert!(message.contains("nested too deeply"), "{message}");
        let call = format!("select {}1{} from s3object", "coalesce(".repeat(depth), ")".repeat(depth));
        assert!(parse_error(&call).is_some(), "function nesting {depth}");
    }
}

#[test]
fn long_not_chains_are_bounded_too() {
    let query = |count: usize| format!("select * from s3object where {}a = 1", "not ".repeat(count));
    assert_eq!(parse_error(&query(150)), None);
    let (_, message) = parse_error(&query(250)).expect("250 NOTs are rejected");
    assert!(message.contains("nested too deeply"), "{message}");
}

#[test]
fn mutated_sql_never_panics() {
    let seed = "select s.a, count(*) from s3object s where s.b like 'x%' and cast(s.c as int) between 1 and 9 limit 5";
    let mut rng = Rng(0x9e3779b97f4a7c15);
    for round in 0..400 {
        let query = String::from_utf8_lossy(&mutate(seed.as_bytes(), &mut rng)).to_string();
        assert!(catch_panic(|| parse_select_statement(&query).is_ok()).is_ok(), "mutation {round}: {query:?}");
    }
}

/// What replaces a word of a statement: the words every place of the grammar either takes or refuses with a list of what it
/// expected.
const REPLACEMENTS: &[&str] = &[
    ")", "(", ",", "*", "select", "from", "where", "and", "or", "not", "'x", "1", "1.5", "[", "]", ".", "as", "in", "between", "like", "is", "cast(", "-", "s3object", "year", "leading", "\"q\"", "x",
];

#[test]
fn a_statement_cut_or_changed_at_every_word_is_refused_or_accepted_and_never_panics() {
    let cases: Vec<serde_json::Value> = serde_json::from_str(FIXTURE).unwrap();
    let (mut accepted, mut refused) = (0, 0);
    for case in cases.iter().filter(|case| case["ok"].as_bool().unwrap()) {
        let words: Vec<&str> = case["q"].as_str().unwrap().split(' ').collect();
        let mut variants = Vec::new();
        for at in 0..=words.len() {
            variants.push(words[..at].join(" "));
            for replacement in REPLACEMENTS.iter().take_while(|_| at < words.len()) {
                let mut changed = words.clone();
                changed[at] = replacement;
                variants.push(changed.join(" "));
            }
        }
        for query in variants {
            match catch_panic(|| parse_select_statement(&query).is_ok()) {
                Ok(true) => accepted += 1,
                Ok(false) => refused += 1,
                Err(message) => panic!("{query:?} panicked: {message}"),
            }
        }
    }
    assert!(accepted > 1000 && refused > 10_000, "{accepted} accepted, {refused} refused");
}

fn evaluate_in_memory(statement: &str, input: &dyn Record) -> anyhow::Result<Option<serde_json::Value>> {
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
    use super::parser::{ExtractPart, TimePart};
    use super::timestampfuncs::{date_add, date_diff, extract};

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

fn json_input(value: &serde_json::Value) -> crate::internal::s3select::json::Record {
    crate::internal::s3select::json::Record {
        kvs: crate::internal::s3select::jstream::kvs_from_map(value.as_object().expect("an input object")),
        select_format: SELECT_FMT_JSON,
    }
}

fn json_output(record: &dyn Record) -> serde_json::Value {
    let mut bytes = Vec::new();
    record.write_json(&mut bytes);
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
fn from_paths_flatten_nested_arrays_and_keep_the_input_order() {
    use serde_json::json;

    let input = json!({"groups": [
        {"items": [{"id": 1}, {"id": 2}]},
        {"items": []},
        {"items": [{"id": 3}]}
    ]});
    for (path, expected) in [
        ("", vec![input.clone()]),
        ("[*].groups[*].items[*]", vec![json!({"id": 1}), json!({"id": 2}), json!({"id": 3})]),
        ("[*].groups[0].items[1].*", vec![json!({"id": 2})]),
        ("[*].groups[0].items[0].id", vec![json!({"_1": 1})]),
        ("[*].groups[1].items[*]", Vec::new()),
        ("[*].groups[5].items", vec![json!({"_1": null})]),
        ("[*].absent", vec![json!({"_1": {}})]),
    ] {
        let statement = parse_select_statement(&format!("select * from S3Object{path} s")).unwrap();
        let rows = statement.eval_from(Box::new(json_input(&input))).unwrap();
        let actual: Vec<_> = rows.iter().map(|record| json_output(record.as_ref())).collect();
        assert_eq!(actual, expected, "{path}");
    }
}

#[test]
fn from_paths_report_the_failed_lookup_or_unsuitable_row() {
    use serde_json::json;

    let input = json!({"scalar": 4, "object": {"id": 7}, "mixed": [{"id": 1}, true]});
    for (path, expected) in [
        ("scalar.id", "Cannot look up key in non-object value"),
        ("scalar[0]", "Cannot look up array index in non-array value"),
        ("scalar[*]", "Array wildcard used on non-array value"),
        ("scalar.*", "Object wildcard used on non-object value"),
        ("object.*.id", "Invalid usage of object wildcard"),
        ("mixed[*]", "cannot replace internal data in json record with type bool"),
    ] {
        let statement = parse_select_statement(&format!("select * from S3Object[*].{path} s")).unwrap();
        let error = statement.eval_from(Box::new(json_input(&input))).err().expect(path);
        assert_eq!(error.to_string(), expected, "{path}");
    }

    let statement = parse_select_statement("select * from S3Object[*].object s").unwrap();
    let error = statement
        .eval_from(Box::new(crate::internal::s3select::csv::Record::default()))
        .err()
        .expect("a CSV row has no JSON path");
    assert_eq!(as_select_error(&error).unwrap().0, "DataSourcePathUnsupported");
}

#[test]
fn aggregates_distinguish_a_null_value_from_a_filtered_row() {
    use serde_json::json;

    let statement = parse_select_statement(
        "select sum(s.amount) as total, avg(s.amount), min(s.amount) as least, \
         max(s.amount) as most, count(s.amount) as present, count(*) as rows, \
         not count(*) > 3 as fits, count(*) between 2 and 3 as bounded, \
         count(*) in (1, 3) as selected, sum(s.amount) * 2 + max(s.amount) as weighted \
         from S3Object s where s.keep",
    )
    .unwrap();
    assert!(statement.is_aggregated());
    for row in [
        json!({"amount": -2, "keep": true}),
        json!({"amount": 99, "keep": false}),
        json!({"amount": null, "keep": true}),
        json!({"amount": 8.5, "keep": true}),
    ] {
        statement.aggregate_row(&json_input(&row)).unwrap();
    }
    let result = statement.aggregate_result(Box::new(crate::internal::s3select::json::Record::default())).unwrap();
    assert_eq!(
        json_output(result.as_ref()),
        json!({
            "total": 6.5, "_2": 3.25, "least": -2, "most": 8.5, "present": 2, "rows": 3,
            "fits": true, "bounded": true, "selected": true, "weighted": 21.5
        })
    );
}

#[test]
fn aggregates_without_matching_rows_keep_each_functions_empty_result() {
    use serde_json::json;

    let statement = parse_select_statement(
        "select sum(s.amount) as total, avg(s.amount) as average, min(s.amount) as least, \
         max(s.amount) as most, count(*) as rows from S3Object s where s.keep",
    )
    .unwrap();
    statement.aggregate_row(&json_input(&json!({"amount": 4, "keep": false}))).unwrap();
    let result = statement.aggregate_result(Box::new(crate::internal::s3select::json::Record::default())).unwrap();
    assert_eq!(json_output(result.as_ref()), json!({"total": 0, "average": null, "least": null, "most": null, "rows": 0}));
}

#[test]
fn numeric_aggregation_reads_csv_numbers_and_preserves_the_total_after_a_bad_value() {
    use serde_json::json;

    let statement = parse_select_statement("select sum(s._1) as total from S3Object s").unwrap();
    for number in ["2", "4.5"] {
        let row = crate::internal::s3select::csv::Record { csv_record: vec![number.into()], ..Default::default() };
        statement.aggregate_row(&row).unwrap();
    }
    let invalid = crate::internal::s3select::csv::Record { csv_record: vec!["unavailable".into()], ..Default::default() };
    assert_eq!(statement.aggregate_row(&invalid).unwrap_err().to_string(), "SUM() requires a numeric argument");
    let result = statement.aggregate_result(Box::new(crate::internal::s3select::json::Record::default())).unwrap();
    assert_eq!(json_output(result.as_ref()), json!({"total": 6.5}));
}

#[test]
fn like_and_not_like_filter_memory_rows_and_type_check_their_arguments() {
    use serde_json::json;

    let row = json_input(&json!({"name":"catalog","group_id":3}));
    for (predicate, matches) in [
        ("s.name like 'c_t%'", true),
        ("s.name like 'b%'", false),
        ("s.name not like 'b%'", true),
        ("s.name not like 'c%'", false),
        ("s.name like 'c%' escape '!'", true),
    ] {
        let query = format!("select s.name as result from s3object s where {predicate}");
        assert_eq!(
            evaluate_in_memory(&query, &row).unwrap(),
            matches.then(|| json!({"result":"catalog"})),
            "{predicate}"
        );
    }

    for (predicate, detail) in [
        ("s.name like 'c%' escape 'ab'", "invalid ESCAPE character"),
        ("s.name like 7", "requires string arguments"),
        ("s.group_id like '3%'", "requires string arguments"),
    ] {
        let query = format!("select s.name from s3object s where {predicate}");
        let error = evaluate_in_memory(&query, &row).unwrap_err();
        assert_eq!(as_select_error(&error).unwrap().0, "LikeInvalidInputs");
        assert!(format!("{error:#}").contains(detail), "{error:#}");
    }
}

#[test]
fn boolean_predicates_short_circuit_and_membership_accepts_paths_lists_and_scalars() {
    use serde_json::json;

    let row = json_input(&json!({"name":"catalog","qty":3,"sizes":[2,3,4]}));
    for (predicate, matches) in [
        ("s.name = 'catalog' OR s.qty like '3%'", true),
        ("s.name = 'other' AND s.qty like '3%'", false),
        ("s.name = 'catalog' AND s.qty = 3", true),
        ("s.name = 'other' OR s.qty = 7", false),
        ("s.qty IN (1, 3)", true),
        ("s.qty IN s.sizes", true),
        ("7 IN s.sizes", false),
        ("s.qty IN s.qty", true),
    ] {
        let query = format!("select s.name as result from s3object s where {predicate}");
        assert_eq!(
            evaluate_in_memory(&query, &row).unwrap(),
            matches.then(|| json!({"result":"catalog"})),
            "{predicate}"
        );
    }

    let error = evaluate_in_memory("select s.name from s3object s where s.name = 'other' OR 7", &row).unwrap_err();
    assert!(format!("{error:#}").contains("expected bool"), "{error:#}");
}
