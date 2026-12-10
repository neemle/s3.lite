use super::*;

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
