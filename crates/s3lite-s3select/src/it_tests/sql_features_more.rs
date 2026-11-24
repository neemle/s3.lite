//! More of the SQL subset: columns against columns, how floats are written, typed values in JSON output.
use crate::it_tests::sql_features::{check, Table, CSV_USE, JSON_OUT, PEOPLE};
use crate::it_tests::support::CSV_OUT;

#[tokio::test]
async fn columns_compare_with_columns_by_what_they_hold() {
    let table: Table = &[
        ("select s.name from s3object s where s.id < s.score", "alice\nbob\ncarol\n"),
        ("select s.name from s3object s where s.id = s.id", "alice\nbob\ncarol\n"),
        ("select s.name from s3object s where s.score = s.score", "alice\nbob\ncarol\n"),
        ("select s.name from s3object s where s.score > s.id and s.id <= s.score", "alice\nbob\ncarol\n"),
        ("select s.name from s3object s where s.flag = s.flag", "alice\nbob\ncarol\n"),
        ("select s.name from s3object s where s.name = s.name", "alice\nbob\ncarol\n"),
        ("select s.name from s3object s where s.name != s.note", "alice\nbob\ncarol\n"),
        ("select s.name from s3object s where s.flag = 'true'", "alice\ncarol\n"),
        ("select s.name from s3object s where s.id = s.flag", "alice\n"),
        ("select s.name from s3object s where s.joined = cast('2022T' as timestamp)", "|stream InternalError: cannot compare values of different types"),
        ("select s.name from s3object s where s.nothing = 1", "|stream InternalError: column nothing not found"),
        ("select min(s.name), max(s.name) from s3object s", "|stream InternalError: MIN() requires a numeric argument"),
    ];
    check("column comparisons", PEOPLE, CSV_USE, CSV_OUT, table).await;
}

#[tokio::test]
async fn date_parts_the_functions_do_not_know() {
    let table: Table = &[
        ("select date_add(timezone_hour, 1, cast('2020T' as timestamp)) from s3object s limit 1", "|reject ParseSelectFailure: 1:17: unexpected token \"timezone_hour\" (expected \"YEAR\" | \"MONTH\" | \"DAY\" | \"HOUR\" | \"MINUTE\" | \"SECOND\")"),
        ("select date_diff(timezone_minute, cast('2020T' as timestamp), cast('2021T' as timestamp)) from s3object s limit 1", "|reject ParseSelectFailure: 1:18: unexpected token \"timezone_minute\" (expected \"YEAR\" | \"MONTH\" | \"DAY\" | \"HOUR\" | \"MINUTE\" | \"SECOND\")"),
    ];
    check("date parts", PEOPLE, CSV_USE, CSV_OUT, table).await;
}

#[tokio::test]
async fn analysis_errors_and_limits() {
    let table: Table = &[
        ("select s.name from s3object s where count(*) > 1", "|reject InvalidQuery: WHERE clause cannot have an aggregation"),
        ("select s.name from s3object s where t.a.b = 1", "|reject InvalidQuery: Where clause error: A provided keypath is invalid"),
        ("select s.name from s3object s where sum(s.id) > 1 and s.id > 0", "|reject InvalidQuery: Where clause error: Cannot nest aggregations"),
        ("select s.id from s3object s limit 0", ""),
        ("select s.id from s3object s where s.id > 1 limit 1", "2\n"),
        ("select count(*), s.id from s3object s", "|reject InvalidQuery: Cannot nest aggregations"),
        ("select s.id from s3object s where s.id in (1, 2) and s.name like 'a%' escape 'x'", "1\n"),
        ("select t.id from s3object s", "|reject InvalidQuery: A provided keypath is invalid"),
        ("select s.id from s3object s where s.id in t.a.b", "|reject InvalidQuery: Where clause error: A provided keypath is invalid"),
        ("select a.id from s3object a", "1\n2\n3\n"),
        ("select s3object.id from s3object", "1\n2\n3\n"),
    ];
    check("analysis", PEOPLE, CSV_USE, CSV_OUT, table).await;
    let aliases: Table = &[("select s.id as 'my id', s.name as \"quoted\" from s3object s limit 1", "|reject ParseSelectFailure: 1:32: unexpected token \"as\" (expected \"FROM\")")];
    check("aliases", PEOPLE, CSV_USE, JSON_OUT, aliases).await;
}

#[tokio::test]
async fn floats_are_written_the_way_go_formats_them() {
    let table: Table = &[
        ("select 100000.0 * 10000000000.0, 0.00001 * 1, 123456789.0 * 10, 1.0 / 3 from s3object s limit 1", "1e+15,1e-05,1.23456789e+09,0.3333333333333333\n"),
        ("select 100000.0 * 3, 1234567.0 * 1, 0.0 - 1234567.0, 0.5 / 4 from s3object s limit 1", "300000,1.234567e+06,-1.234567e+06,0.125\n"),
    ];
    check("floats", PEOPLE, CSV_USE, CSV_OUT, table).await;
}

#[tokio::test]
async fn typed_values_in_json_output() {
    let table: Table = &[
        ("select cast(s.joined as timestamp) from s3object s", "{\"_1\":\"2020-01-02T03:04:05Z\"}\n{\"_1\":\"2021-05-06T\"}\n{\"_1\":\"2022T\"}\n"),
        ("select s.id + 0.5, 1 = 1, 'x', 2 as two, (1, 2) from s3object s limit 1", "{\"_1\":1.5,\"_2\":true,\"_3\":\"x\",\"two\":2,\"_5\":[1,2]}\n"),
        ("select 0.0 - 0.0 from s3object s limit 1", "{\"_1\":0}\n"),
    ];
    check("typed json", PEOPLE, CSV_USE, JSON_OUT, table).await;
}

#[tokio::test]
async fn json_numbers_are_written_like_go_and_nested_objects_cannot_be_csv() {
    let object = "{\"a\":1e-7,\"b\":1e21,\"c\":1.5e-7,\"d\":123456789012345680000,\"e\":0.000001,\"f\":-0.0}\n";
    let table: Table = &[("select * from s3object s", "{\"a\":1e-77,\"b\":1e+21,\"c\":1.5e-77,\"d\":123456789012345670000,\"e\":0.000001,\"f\":-0}\n")];
    check("json numbers", object, crate::it_tests::sql_features::JSON_LINES, JSON_OUT, table).await;
    let nested = "{\"o\":{\"x\":1},\"n\":null,\"b\":false,\"u\":18446744073709551615}\n";
    let csv: Table = &[
        ("select s.o from s3object s", "\"{\"\"x\"\":1}\"\n"),
        ("select s.n, s.b, s.u from s3object s", ",false,1.8446744073709552e+19\n"),
    ];
    check("nested objects", nested, crate::it_tests::sql_features::JSON_LINES, CSV_OUT, csv).await;
}

#[tokio::test]
async fn json_values_are_written_with_the_html_escapes_of_go() {
    let object = "{\"a<b\":\"x&y>z\\u2028\\u2029\",\"k\":{\"n\":[1.5,{\"m\":null}],\"o\":{}},\"f\":3.0,\"t\":true,\"e\":\"\\u00e9\"}\n";
    let table: Table = &[(
        "select * from s3object s",
        "{\"a\\u003cb\":\"x\\u0026y\\u003ez\\u2028\\u2029\",\"k\":{\"n\":[1.5,{\"m\":null}],\"o\":{}},\"f\":3,\"t\":true,\"e\":\"\u{e9}\"}\n",
    )];
    check("html escapes", object, crate::it_tests::sql_features::JSON_LINES, JSON_OUT, table).await;
}
