//! Paths in the FROM clause and in expressions on JSON: what rows a path makes, which values it can not make rows of,
//! the wildcards and indexes, and the inputs that have no paths.
use crate::it_tests::sql_features::{check, Table, CSV_NONE, CSV_USE, JSON_DOCUMENT, JSON_LINES};

const NOT_AN_OBJECT: &str = "|stream InternalError: cannot replace internal data in json record with type ";

#[tokio::test]
async fn elements_of_an_array_must_be_objects() {
    let cases: &[(&str, &str, &str)] = &[
        ("{\"v\":[1]}", "select s._1 from s3object[*].v s", "float64"),
        ("{\"v\":[2.5]}", "select s._1 from s3object[*].v s", "float64"),
        ("{\"v\":[\"x\"]}", "select s._1 from s3object[*].v s", "string"),
        ("{\"v\":[true]}", "select s._1 from s3object[*].v s", "bool"),
        ("{\"v\":[null]}", "select s._1 from s3object[*].v s", "<nil>"),
        ("{\"v\":[[1]]}", "select s._1 from s3object[*].v s", "[]interface {}"),
        ("{\"v\":[{\"a\":1},2]}", "select s.a from s3object[*].v s", "float64"),
        ("{\"v\":[{\"b\":2}]}", "select s.a from s3object[*].v[*].a s", "sql.Missing"),
    ];
    for (object, sql, type_name) in cases {
        let expected = format!("{NOT_AN_OBJECT}{type_name}");
        check(object, object, JSON_LINES, "<CSV/>", &[(*sql, expected.as_str())]).await;
    }
}

#[tokio::test]
async fn a_path_to_a_value_makes_one_row_with_one_column() {
    let cases: &[(&str, &str, &str)] = &[
        ("{\"v\":\"text\"}", "select s._1 from s3object[*].v s", "text\n"),
        ("{\"v\":5}", "select s._1 from s3object[*].v s", "5\n"),
        ("{\"v\":2.5}", "select s._1 from s3object[*].v s", "2.5\n"),
        ("{\"v\":true}", "select s._1 from s3object[*].v s", "true\n"),
        ("{\"v\":null}", "select s._1 from s3object[*].v s", "\n"),
        ("{\"v\":1}", "select s._1 from s3object[*].w s", "{}\n"),
        ("{\"v\":[1,2]}", "select s._1 from s3object[*].v[5] s", "\n"),
        ("{\"v\":{\"k\":7}}", "select s.k from s3object[*].v s", "7\n"),
        ("{\"v\":{\"k\":7}}", "select s.k from s3object[*] s", "\n"),
    ];
    for (object, sql, expected) in cases {
        check(object, object, JSON_LINES, "<CSV/>", &[(*sql, *expected)]).await;
    }
}

#[tokio::test]
async fn paths_make_a_row_of_every_object_they_find() {
    let nested = "{\"v\":[{\"k\":1,\"w\":[{\"k\":10},{\"k\":11}]},{\"k\":2,\"w\":[{\"k\":20}]},{\"k\":3,\"w\":[]}]}";
    let table: Table = &[
        ("select s.k from s3object[*].v s", "1\n2\n3\n"),
        ("select s.k from s3object[*].v[1] s", "2\n"),
        ("select s.k from s3object[*].v[7] s", "\n"),
        ("select s.k from s3object[*].v[*].w[*] s", "10\n11\n20\n"),
        ("select s.k from s3object[*].v[*].w[*] s where s.k > 10", "11\n20\n"),
        ("select s.k from s3object[*].v[0].w[1] s", "11\n"),
        ("select count(*) from s3object[*].v s", "3\n"),
        ("select s.k from s3object[*].v[0].k s", "\n"),
    ];
    check("array of objects", nested, JSON_LINES, "<CSV/>", table).await;
    check("array of objects, one document", nested, JSON_DOCUMENT, "<CSV/>", table).await;
}

#[tokio::test]
async fn paths_in_expressions_walk_objects_arrays_and_wildcards() {
    let document = "{\"v\":[{\"k\":1,\"w\":[{\"k\":10},{\"k\":11}]},{\"k\":2,\"w\":[{\"k\":20}]},{\"k\":3}],\"m\":[[1,2],[3,4]],\"o\":{\"a\":1,\"b\":[true]},\"s\":\"text\"}";
    let table: Table = &[
        ("select s.v[*].k from s3object s", "\"[1,2,3]\"\n"),
        ("select s.v[*].w[*].k from s3object s", "\"[10,11,20,{}]\"\n"),
        ("select s.v[*].zz from s3object s", "\"[{},{},{}]\"\n"),
        ("select s.m[*][1] from s3object s", "\"[2,4]\"\n"),
        ("select s.m[1][0], s.m[0][5] from s3object s", "3,\n"),
        ("select s.o.* from s3object s", "\"{\"\"a\"\":1,\"\"b\"\":[true]}\"\n"),
        ("select s.o.b[0], s.o.a from s3object s", "true,1\n"),
        ("select s.o.*.a from s3object s", "|stream InternalError: Invalid usage of object wildcard"),
        ("select s.s.* from s3object s", "|stream InternalError: Object wildcard used on non-object value"),
        ("select s.v.k from s3object s", "|stream InternalError: Cannot look up key in non-object value"),
        ("select s.o[0] from s3object s", "|stream InternalError: Cannot look up array index in non-array value"),
        ("select s.o[*] from s3object s", "|stream InternalError: Array wildcard used on non-array value"),
        ("select s.v[*][0] from s3object s", "|stream InternalError: Cannot look up array index in non-array value"),
    ];
    check("walks", document, JSON_LINES, "<CSV/>", table).await;
}

#[tokio::test]
async fn paths_in_the_from_clause_need_json_input() {
    let table: Table = &[
        ("select s.a from s3object[*] s", "1\n"),
        ("select s.a from s3object[*].x s", "|stream DataSourcePathUnsupported: Data source: path not supported"),
    ];
    check("csv", "a,b\n1,2\n", CSV_USE, "<CSV/>", table).await;
    let positional: Table = &[
        ("select s._1 from s3object[*] s", "a\n1\n"),
        ("select s._1 from s3object[*].x s", "|stream DataSourcePathUnsupported: Data source: path not supported"),
    ];
    check("csv without header", "a,b\n1,2\n", CSV_NONE, "<CSV/>", positional).await;
}
