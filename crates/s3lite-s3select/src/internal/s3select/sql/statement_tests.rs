use serde_json::{Value, json};

use super::{Record, SELECT_FMT_JSON, parse_select_statement};
use crate::internal::s3select::{json as json_record, jstream};

fn record(value: &Value) -> Box<dyn Record> {
    Box::new(json_record::Record {
        kvs: jstream::kvs_from_map(value.as_object().unwrap()),
        select_format: SELECT_FMT_JSON,
    })
}

fn json_value(record: &dyn Record) -> Value {
    let mut bytes = Vec::new();
    record.write_json(&mut bytes);
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
fn projections_keep_implicit_names_for_columns_and_generate_names_for_array_elements() {
    let query = "select sku, s.details['warehouse'] as location, s.counts[0] from s3object s";
    let source = record(&json!({"sku":"C-3","details":{"warehouse":"west"},"counts":[7,8]}));
    let output = Box::new(json_record::new_record(SELECT_FMT_JSON));
    let mut statement = parse_select_statement(query).unwrap();
    for _ in 0..2 {
        let result = statement
            .evaluate(source.as_ref(), output.duplicate(None))
            .unwrap()
            .unwrap();
        assert_eq!(
            json_value(result.as_ref()),
            json!({"sku":"C-3","location":"west","_3":7})
        );
    }
}

#[test]
fn from_rows_reject_array_elements_that_cannot_be_records() {
    let statement = parse_select_statement("select * from s3object[*].items s").unwrap();
    for (items, detail) in [
        (json!(["unavailable"]), "string"),
        (json!([null]), "<nil>"),
        (json!([true]), "bool"),
        (json!([[1, 2]]), "[]interface {}"),
        (json!([1.25]), "float64"),
    ] {
        let error = statement.eval_from(record(&json!({"items":items}))).err().unwrap();
        assert!(error.to_string().ends_with(detail), "{error:#}");
    }
}

#[test]
fn from_paths_project_scalar_and_missing_fields_as_single_columns() {
    let stmt = parse_select_statement("select * from s3object[*].inventory s").unwrap();
    for (source, expected) in [
        (json!({"inventory":18}), json!({"_1":18})),
        (json!({"location":"west"}), json!({"_1":{}})),
    ] {
        let rows = stmt.eval_from(record(&source)).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(json_value(rows[0].as_ref()), expected);
    }
}

#[test]
fn from_wildcard_reports_the_missing_row_type_when_an_element_omits_its_field() {
    let stmt = parse_select_statement("select * from s3object[*].items[*].inventory s").unwrap();
    let source = json!({"items":[{"inventory":{"quantity":14}}, {"elsewhere":{}}]});
    let error = stmt.eval_from(record(&source)).err().unwrap();
    assert!(error.to_string().ends_with("sql.Missing"), "{error:#}");
}

#[test]
fn aggregate_where_excludes_rows_that_do_not_match() {
    let stmt = parse_select_statement("select sum(s.quantity) from s3object s where s.quantity > 5").unwrap();
    for quantity in [4, 8, 2] {
        stmt.aggregate_row(record(&json!({"quantity":quantity})).as_ref())
            .unwrap();
    }
    let output = Box::new(json_record::new_record(SELECT_FMT_JSON));
    let result = stmt.aggregate_result(output).unwrap();
    assert_eq!(json_value(result.as_ref()), json!({"_1":8}));
}

#[test]
fn invalid_arguments_report_the_sql_function_that_rejected_them() {
    let source = record(&json!({"sku":"C-3", "arr":[1,2], "expiry":"unknown"}));
    for (expr, expected) in [
        ("char_length(4)", "expects a string argument"),
        ("lower(4)", "LOWER expects a string argument"),
        ("upper(4)", "UPPER expects a string argument"),
        (
            "date_add(day, 'many', '2026-01-01T')",
            "QUANTITY must be a numeric argument",
        ),
        ("date_add(day, 2, 18)", "expects a timestamp argument"),
        ("date_diff(day, 18, '2026-01-01T')", "expects two timestamp arguments"),
        ("date_diff(day, '2026-01-01T', 18)", "expects two timestamp arguments"),
        ("extract(year from 18)", "Expected a timestamp argument"),
        ("substring(10, 1, 2)", "Incorrect argument type passed to SUBSTRING"),
        ("substring('abc', 'one', 2)", "Incorrect type for start index argument"),
        ("substring('abc', 1, 'two')", "Incorrect type for length argument"),
        ("substring('abc', 1, -2)", "Negative length argument"),
        ("trim(leading 2 from 'abc')", "TRIM() received a non-string argument"),
        ("trim(2)", "TRIM() received a non-string argument"),
        ("-(true)", "mismatched types"),
        ("s.sku like 'C%' escape 'xx'", "invalid ESCAPE character"),
        ("trim(trailing 'x' from 'sku-x')", "Trim argument is invalid"),
        ("cast((1/0) as int)", "cannot divide by 0"),
        ("cast(s.arr as string)", "cannot cast ARRAY to string type"),
        ("substring((1/0), 1, 2)", "cannot divide by 0"),
        ("substring('abc', (1/0), 2)", "cannot divide by 0"),
        ("substring('abc', 1, (1/0))", "cannot divide by 0"),
        ("date_add(day, (1/0), '2026T')", "cannot divide by 0"),
        ("date_add(day, 1, (1/0))", "cannot divide by 0"),
        ("date_add(day, 1, s.expiry)", "parsing time"),
        ("date_add(year, 2147483647, '2026T')", "out of the range of timestamps"),
        ("date_add(month, 2147483647, '2026T')", "out of the range of timestamps"),
        ("date_add(day, 2147483647, '2026T')", "out of the range of timestamps"),
        ("date_diff(day, (1/0), '2026T')", "cannot divide by 0"),
        ("date_diff(day, '2026T', (1/0))", "cannot divide by 0"),
        ("date_diff(day, s.expiry, '2026T')", "parsing time"),
        ("date_diff(day, '2026T', s.expiry)", "parsing time"),
        ("extract(year from (1/0))", "cannot divide by 0"),
        ("extract(year from s.expiry)", "parsing time"),
        ("TRIM(LEADING (1/0) FROM 'abc')", "cannot divide by 0"),
        ("TRIM((1/0))", "cannot divide by 0"),
        ("coalesce((1/0), 'default')", "cannot divide by 0"),
        ("14 between (1/0) and 15", "cannot divide by 0"),
        ("14 between 1 and (1/0)", "cannot divide by 0"),
        ("TRUE between TRUE and FALSE", "invalid comparison operator"),
        ("14 between 1 and TRUE", "invalid comparison operator"),
        ("14 = 1/0", "cannot divide by 0"),
        ("14 < TRUE", "invalid comparison operator"),
        ("1 + 1/0", "cannot divide by 0"),
        ("1 * (1/0)", "cannot divide by 0"),
        ("TRUE + 1", "mismatched types"),
        ("14 in (1, 1/0)", "cannot divide by 0"),
        ("'SKU' in s.sku[*]", "Array wildcard used on non-array value"),
        ("'SKU' like (1/0)", "cannot divide by 0"),
        ("'SKU' like TRUE", "LIKE clause requires string arguments"),
        ("'SKU' like 'S%' escape (1/0)", "cannot divide by 0"),
        ("'SKU' like 'S%' escape TRUE", "LIKE clause requires string arguments"),
        ("s.sku[*].id", "Array wildcard used on non-array value"),
    ] {
        let query = format!("select {expr} from s3object s");
        let mut stmt = parse_select_statement(&query).unwrap_or_else(|e| panic!("{query}: {e:#}"));
        let output = Box::new(json_record::new_record(SELECT_FMT_JSON));
        let error = stmt
            .evaluate(source.as_ref(), output)
            .err()
            .unwrap_or_else(|| panic!("{expr} was accepted"));
        assert!(
            error.chain().any(|part| part.to_string().contains(expected)),
            "{expr}: {error:#}"
        );
    }
}

#[test]
fn predicates_handle_out_of_range_values_and_short_like_candidates() {
    let source = record(&json!({"sku":"C-3"}));
    let query = concat!(
        "select 14 between 1 and 10 as above, 0 between 1 and 10 as below, ",
        "'a' like 'a_' as short, 'b' like 'a_' as different, ",
        "'SKU' in (1, false) as member, sku is 'C-3' as matches, 2+3 from s3object",
    );
    let mut stmt = parse_select_statement(query).unwrap();
    let output = Box::new(json_record::new_record(SELECT_FMT_JSON));
    let result = stmt.evaluate(source.as_ref(), output).unwrap().unwrap();
    assert_eq!(
        json_value(result.as_ref()),
        json!({"above":false,"below":false,"short":false,"different":false,"member":false,"matches":true,"_7":5})
    );
}

#[test]
fn malformed_like_patterns_in_data_report_the_escape_error() {
    let source = record(&json!({"sku":"C-3", "pattern":"C\u{0000}"}));
    let mut stmt = parse_select_statement("select sku like pattern from s3object").unwrap();
    let output = Box::new(json_record::new_record(SELECT_FMT_JSON));
    let error = stmt.evaluate(source.as_ref(), output).err().unwrap();
    assert!(error.to_string().contains("escape sequence"), "{error:#}");
}

#[test]
fn an_object_wildcard_in_the_from_path_retains_the_root_record() {
    let source = json!({"sku":"C-3", "quantity":14});
    let stmt = parse_select_statement("select * from s3object[*].*").unwrap();
    let rows = stmt.eval_from(record(&source)).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(json_value(rows[0].as_ref()), source);
}

#[test]
fn csv_path_evaluation_rejects_a_bare_alias_and_a_final_array_index() {
    use crate::internal::s3select::{RuntimeFault, csv};

    for (column, expected) in [("s", "index out of range"), ("s[0]", "keypath is invalid")] {
        let source = csv::new_record();
        let query = format!("select {column} from s3object s");
        let mut stmt = parse_select_statement(&query).unwrap();
        let output = Box::new(csv::new_record());
        let error = stmt.evaluate(&source, output).err().unwrap();
        assert!(
            format!("{error:#}").to_ascii_lowercase().contains(expected),
            "{query}: {error:#}"
        );
        assert_eq!(error.is::<RuntimeFault>(), column == "s");
    }
}

#[test]
fn a_nested_lookup_error_propagates_from_an_array_wildcard() {
    let source = record(&json!({"items":[{"qty":4}, "unavailable"]}));
    let mut stmt = parse_select_statement("select s.items[*].qty from s3object s").unwrap();
    let output = Box::new(json_record::new_record(SELECT_FMT_JSON));
    let error = stmt.evaluate(source.as_ref(), output).err().unwrap();
    assert!(
        error.to_string().contains("Cannot look up key in non-object value"),
        "{error:#}"
    );
}

#[test]
fn scalar_and_array_membership_are_distinct_and_utcnow_is_evaluated() {
    let source = record(&json!({"coords":[3,5], "candidates":[[3],[1,2,3]]}));
    let mut stmt =
        parse_select_statement("select coords in candidates as member, UTCNOW() as sampled from s3object").unwrap();
    let output = Box::new(json_record::new_record(SELECT_FMT_JSON));
    let result = stmt.evaluate(source.as_ref(), output).unwrap().unwrap();
    let values = json_value(result.as_ref());
    assert_eq!(values["member"], false);
    let timestamp = super::parse_sql_timestamp(values["sampled"].as_str().unwrap()).unwrap();
    assert_eq!(timestamp.offset().local_minus_utc(), 0);
}

#[test]
fn projections_omit_missing_values_and_keep_structured_json_columns() {
    let source = record(&json!({"sku":"C-3", "details":{"count":14}}));
    let mut stmt =
        parse_select_statement("select s.details as data, MISSING as absent, s.location as location from s3object s")
            .unwrap();
    let output = Box::new(json_record::new_record(SELECT_FMT_JSON));
    let result = stmt.evaluate(source.as_ref(), output).unwrap().unwrap();
    assert_eq!(json_value(result.as_ref()), json!({"data":{"count":14}}));
}

#[test]
fn timestamp_and_trim_keywords_keep_their_positional_meaning() {
    let source = record(&json!({"sku":"C-3"}));
    let mut stmt = parse_select_statement(concat!(
        "select TRIM(TRAILING '/' FROM 'prefix/path/') as prefix, ",
        "DATE_DIFF(MINUTE, '2026-01-01T00:00Z', '2026-01-01T00:25Z') as minutes, ",
        "DATE_DIFF(YEAR, '2024-02-01T', '2026-02-01T') as years from s3object",
    ))
    .unwrap();
    let output = Box::new(json_record::new_record(SELECT_FMT_JSON));
    let result = stmt.evaluate(source.as_ref(), output).unwrap().unwrap();
    assert_eq!(
        json_value(result.as_ref()),
        json!({"prefix":"prefix/path","minutes":25,"years":2})
    );
}

#[test]
fn aggregate_count_and_sum_ignore_null_inputs() {
    let query = "select count(s.quantity) as available, sum(s.quantity) as total from s3object s";
    let stmt = parse_select_statement(query).unwrap();
    for value in [json!(null), json!(14)] {
        stmt.aggregate_row(record(&json!({"quantity": value})).as_ref())
            .unwrap();
    }
    let output = Box::new(json_record::new_record(SELECT_FMT_JSON));
    let result = stmt.aggregate_result(output).unwrap();
    assert_eq!(json_value(result.as_ref()), json!({"available":1,"total":14}));
}

#[test]
fn aggregation_keeps_constant_projections_and_propagates_predicate_and_argument_errors() {
    let source = record(&json!({"quantity":14}));
    let stmt = parse_select_statement("select count(*) as rows, upper('bulk') as kind from s3object").unwrap();
    stmt.aggregate_row(source.as_ref()).unwrap();
    let output = Box::new(json_record::new_record(SELECT_FMT_JSON));
    let result = stmt.aggregate_result(output).unwrap();
    assert_eq!(json_value(result.as_ref()), json!({"rows":1,"kind":"BULK"}));

    for query in [
        "select count(1/0) from s3object",
        "select sum(1/0) from s3object",
        "select sum(quantity) from s3object where 1/0 > 0",
    ] {
        let stmt = parse_select_statement(query).unwrap();
        let error = stmt.aggregate_row(source.as_ref()).unwrap_err();
        assert!(error.to_string().contains("cannot divide by 0"), "{query}: {error:#}");
    }
}

#[test]
fn invalid_like_aggregates_are_rejected_when_the_result_is_evaluated() {
    for query in [
        "select '14' like sum(s.quantity) from s3object s",
        "select '14' like sum(s.quantity) escape count(*) from s3object s",
    ] {
        let stmt = parse_select_statement(query).unwrap();
        assert!(stmt.is_aggregated());
        let source = record(&json!({"quantity":14}));
        stmt.aggregate_row(source.as_ref()).unwrap();
        let output = Box::new(json_record::new_record(SELECT_FMT_JSON));
        let error = stmt.aggregate_result(output).err().unwrap();
        assert!(format!("{error:#}").contains("LIKE clause requires string arguments"));
    }
}

#[test]
fn where_clauses_type_check_predicates_and_propagate_errors_in_boolean_operands() {
    let source = record(&json!({"sku":"C-3", "quantity":12}));
    for (predicate, expected) in [
        ("12", "WHERE expression did not return bool"),
        ("NOT quantity", "expected bool"),
        ("TRUE AND quantity", "expected bool"),
        ("NOT (1/0 > 3)", "cannot divide by 0"),
        ("TRUE AND 1/0 > 3", "cannot divide by 0"),
        ("FALSE OR 1/0 > 3", "cannot divide by 0"),
    ] {
        let query = format!("select sku from s3object where {predicate}");
        let stmt = parse_select_statement(&query).unwrap();
        let error = stmt.is_passing_where_clause(source.as_ref()).unwrap_err();
        assert!(error.to_string().contains(expected), "{query}: {error:#}");
    }
}

#[test]
fn projection_defaults_use_the_unaliased_table_and_preserve_character_lengths() {
    let source = record(&json!({"S3Object":"C-3", "label":"café"}));
    let mut stmt = parse_select_statement(
        "select S3Object, character_length(label) as characters, 9223372036854775808 as total from s3object",
    )
    .unwrap();
    let output = Box::new(json_record::new_record(SELECT_FMT_JSON));
    let result = stmt.evaluate(source.as_ref(), output).unwrap().unwrap();
    let values = json_value(result.as_ref());
    assert_eq!(values["S3Object"], "C-3");
    assert_eq!(values["characters"], 4);
    assert_eq!(values["total"].as_f64(), Some(9223372036854775808.0));
}

#[test]
fn aggregate_conditions_receive_rows_on_both_sides_of_the_expression() {
    let query = concat!(
        "select count(*) between min(s.quantity) and max(s.quantity) as in_range, ",
        "count(*) in (min(s.quantity), max(s.quantity)) as at_edge ",
        "from s3object s",
    );
    let stmt = parse_select_statement(query).unwrap();
    for quantity in [3, 6, 3] {
        stmt.aggregate_row(record(&json!({"quantity":quantity})).as_ref())
            .unwrap();
    }
    let output = Box::new(json_record::new_record(SELECT_FMT_JSON));
    let result = stmt.aggregate_result(output).unwrap();
    assert_eq!(json_value(result.as_ref()), json!({"in_range":true,"at_edge":true}));
}

#[test]
fn list_membership_compares_nested_items_and_mixed_number_representations() {
    let source = record(&json!({"zone":"east", "coord":[3,5], "nearby":[[3,5.00000001],[1,2]]}));
    let mut stmt = parse_select_statement(
        "select zone in ('east') as same, coord in nearby as close, coord in ((3, 4), (3, 5)) as member from s3object",
    )
    .unwrap();
    let output = Box::new(json_record::new_record(SELECT_FMT_JSON));
    let result = stmt.evaluate(source.as_ref(), output).unwrap().unwrap();
    assert_eq!(
        json_value(result.as_ref()),
        json!({"same":true,"close":true,"member":true})
    );
}

#[test]
fn aggregate_fields_inside_a_selected_tuple_receive_every_record() {
    let statement =
        parse_select_statement("select (sum(s.quantity), max(s.quantity), count(*)) as totals from s3object s")
            .unwrap();
    for quantity in [4, 8, 2] {
        let source = record(&json!({"quantity":quantity}));
        statement.aggregate_row(source.as_ref()).unwrap();
    }
    let output = Box::new(json_record::new_record(SELECT_FMT_JSON));
    let result = statement.aggregate_result(output).unwrap();
    assert_eq!(json_value(result.as_ref()), json!({"totals":[14,8,3]}));
}

#[test]
fn aggregations_inside_of_functions_receive_every_record() {
    for (projection, expected) in [
        ("coalesce(sum(cast(s.a as int)), 0)", json!(3)),
        ("cast(sum(s.a) as int)", json!(3)),
        ("coalesce(count(*), 0)", json!(2)),
        ("coalesce(count(s.a), 0)", json!(2)),
        ("nullif(avg(s.a), 0)", json!(1.5)),
        ("coalesce(max(s.a) + min(s.a), 0)", json!(3)),
        ("lower(cast(count(*) as string))", json!("2")),
        ("char_length(cast(count(*) as string))", json!(1)),
        ("TRIM(LEADING cast(count(*) as string) FROM cast(count(*) as string))", json!("")),
        ("substring(cast(count(*) as string), count(*) - 1, count(*))", json!("2")),
        ("date_diff(day, date_add(day, count(*), '2026-01-01T'), '2026-01-05T')", json!(2)),
        ("date_diff(day, '2026-01-01T', date_add(day, count(*), '2026-01-01T'))", json!(2)),
        ("extract(day from date_add(day, count(*), '2026-01-05T'))", json!(7)),
    ] {
        let query = format!("select {projection} as result from s3object s");
        let statement = parse_select_statement(&query).unwrap_or_else(|e| panic!("{query}: {e:#}"));
        for a in [1, 2] {
            statement.aggregate_row(record(&json!({"a":a})).as_ref()).unwrap();
        }
        let output = Box::new(json_record::new_record(SELECT_FMT_JSON));
        let result = statement.aggregate_result(output).unwrap();
        assert_eq!(json_value(result.as_ref()), json!({"result":expected}), "{query}");
    }
}
