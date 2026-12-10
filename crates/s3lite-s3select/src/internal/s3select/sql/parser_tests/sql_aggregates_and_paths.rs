use super::*;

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
