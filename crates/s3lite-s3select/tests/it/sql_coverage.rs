//! The corners of the SQL subset that the other tables do not reach: aggregations inside of other expressions, the
//! comparison of every pair of types, the values Go formats in its own way, LIKE with NUL characters, dates given as text and
//! the errors of every function. One table per object; a failing table lists all of its differing cases at once.
use crate::sql_features::{check, Table, CSV_NONE, CSV_USE, DOCUMENTS, JSON_LINES, JSON_OUT, PEOPLE};
use crate::support::CSV_OUT;

#[tokio::test]
async fn aggregations_inside_of_other_expressions() {
    let table: Table = &[
        ("select not count(*) > 5 from s3object s", "true\n"),
        ("select count(*) between 1 and 5, count(*) not between 1 and 2 from s3object s", "true,true\n"),
        ("select count(*) in (3, 4) from s3object s", "true\n"),
        ("select count(*) like '3' from s3object s", "|stream LikeInvalidInputs: Invalid argument given to the LIKE clause in the SQL expression."),
        ("select count(*) like '3' escape 'x' from s3object s", "|stream LikeInvalidInputs: Invalid argument given to the LIKE clause in the SQL expression."),
        ("select (count(*), sum(s.id)) from s3object s", "\"[3,6]\"\n"),
        ("select (count(*)) from s3object s", "3\n"),
        ("select coalesce(sum(s.id), 0), upper(cast(count(*) as string)) from s3object s", "0,0\n"),
        ("select sum(s.id, s.id) from s3object s", "|reject InvalidQuery: SUM takes exactly one argument"),
        ("select avg(s.id) from s3object s where s.id = '99'", "\n"),
        ("select avg(s.id), sum(s.id), min(s.id), max(s.id), count(s.id) from s3object s", "2,6,1,3,3\n"),
        ("select count(count(*)) from s3object s", "|reject InvalidQuery: Cannot nest aggregations"),
        ("select sum(s.id) from s3object s where count(*) > 1", "|reject InvalidQuery: WHERE clause cannot have an aggregation"),
        ("select max(s.name) from s3object s", "|stream InternalError: MAX() requires a numeric argument"),
        ("select avg(s.name) from s3object s", "|stream InternalError: AVG() requires a numeric argument"),
        ("select count(* s.id) from s3object s", "3\n"),
        ("select count(s.id + 1), sum(s.id * 2), max(s.id - 1) from s3object s", "3,12,2\n"),
    ];
    check("aggregations inside", PEOPLE, CSV_USE, CSV_OUT, table).await;
    let aliased: Table = &[("select count(*) as c, sum(s.id) as total, avg(s.score) from s3object s", "{\"c\":3,\"total\":6,\"_3\":20.166666666666668}\n")];
    check("aggregation aliases", PEOPLE, CSV_USE, JSON_OUT, aliased).await;
}

#[tokio::test]
async fn aggregations_of_json_values() {
    let table: Table = &[
        ("select count(s.nil), count(s.nope), count(s.id), min(s.f), max(s.f), sum(s.f), avg(s.f) from s3object s", "1,2,2,1.5,2,3.5,1.75\n"),
        ("select sum(s.nil), min(s.nil), max(s.nope), avg(s.nil) from s3object s", "|stream InternalError: MAX() requires a numeric argument"),
        ("select sum(s.name) from s3object s", "|stream InternalError: SUM() requires a numeric argument"),
        ("select max(s.id), min(s.id), max(s.f), min(s.f) from s3object s", "2,1,2,1.5\n"),
    ];
    check("json aggregations", DOCUMENTS, JSON_LINES, CSV_OUT, table).await;
}

#[tokio::test]
async fn in_lists_and_paths() {
    let table: Table = &[
        ("select s.name from s3object s where (1, 2) in ((1.0, 2.0), (3, 4))", "alice\nbob\ncarol\n"),
        ("select s.name from s3object s where (1, 2) in ((5, 6), (3, 4))", ""),
        ("select s.name from s3object s where (1, 2) in ((1, 2), (3, 4, 5))", "alice\nbob\ncarol\n"),
        ("select s.name from s3object s where (1, 2) in ((3, 4, 5), (7, 8))", ""),
        ("select s.name from s3object s where (1, 2) in ((1.0, 3), (5, 6))", ""),
        ("select s.name from s3object s where s.id in s.id", "alice\nbob\ncarol\n"),
        ("select s.name from s3object s where 2.0 in (1.0000001, 2)", "alice\nbob\ncarol\n"),
        ("select s.name from s3object s where 'a' in ('a')", "alice\nbob\ncarol\n"),
        ("select s.name from s3object s where [1, 2] in ([1, 2], [3])", "alice\nbob\ncarol\n"),
        ("select s.name from s3object s where null in (null, 1)", "alice\nbob\ncarol\n"),
    ];
    check("in", PEOPLE, CSV_USE, CSV_OUT, table).await;
    let documents: Table = &[
        ("select s.name from s3object s where 'a' in s.tags[*]", "alice\n"),
        ("select s.name from s3object s where 2 in s.tags[2].deep[*]", "alice\n"),
        ("select s.name from s3object s where 5 in s.nested.x.y", "alice\n"),
        ("select s.name from s3object s where s.f in s.f", "alice\nbob\n"),
    ];
    check("in paths", DOCUMENTS, JSON_LINES, CSV_OUT, documents).await;
}

#[tokio::test]
async fn paths_of_csv_records() {
    let table: Table = &[
        ("select s._1[0] from s3object s", "|stream InternalError: A provided keypath is invalid"),
        ("select s._1[*] from s3object s", "|stream InternalError: A provided keypath is invalid"),
        ("select s._1.* from s3object s", "|stream InternalError: A provided keypath is invalid"),
        ("select s3object from s3object", "|stream InternalError: runtime error: index out of range [-1]"),
        ("select s from s3object s", "|stream InternalError: runtime error: index out of range [-1]"),
        ("select s.name.x from s3object s", "|stream InternalError: column x not found"),
        ("select s.a or s.b from s3object s", "|stream InternalError: column a not found"),
        ("select s.id as ident from s3object s limit 1", "1\n"),
    ];
    check("csv paths", PEOPLE, CSV_USE, CSV_OUT, table).await;
}

#[tokio::test]
async fn object_wildcards_and_records_of_json() {
    let table: Table = &[
        ("select s.*, s.id from s3object s limit 1", "{\"_1\":{\"id\":1,\"name\":\"alice\",\"tags\":[\"a\",\"b\",{\"deep\":[1,2]}],\"nested\":{\"x\":{\"y\":5}},\"nil\":null,\"flag\":true,\"f\":1.5},\"id\":1}\n"),
        ("select s.nested.* from s3object s limit 1", "{\"_1\":{\"x\":{\"y\":5}}}\n"),
        ("select s.tags.* from s3object s limit 1", "|stream InternalError: Object wildcard used on non-object value"),
        ("select s.nested.*.x from s3object s limit 1", "|stream InternalError: Invalid usage of object wildcard"),
        ("select s.tags[*].deep[*] from s3object s where s.id = 1", "|stream InternalError: Cannot look up key in non-object value"),
        ("select s from s3object s limit 1", "{}\n"),
        ("select s3object from s3object limit 1", "{}\n"),
    ];
    check("json wildcards", DOCUMENTS, JSON_LINES, JSON_OUT, table).await;
}

#[tokio::test]
async fn comparisons_of_every_pair_of_types() {
    let table: Table = &[
        ("select null = 1, null != 1, 1 = null, null = null, null is null, null is not null from s3object s limit 1", "false,true,false,true,true,false\n"),
        ("select 1 != 'a', 1 = 'a', true != 1, true = 1 from s3object s limit 1", "true,false,true,false\n"),
        ("select (1, 2) != 5, (1, 2) = 5 from s3object s limit 1", "true,false\n"),
        ("select (1, 2) = (1, 2, 3), (1, 2) = (1, 3), (1, 2) = (1, 2) from s3object s limit 1", "false,false,true\n"),
        ("select (1, 2) != (1, 3), (1, 2) != (1, 2) from s3object s limit 1", "true,false\n"),
        ("select (1, 2, 3) != (1, 2) from s3object s limit 1", "false\n"),
        ("select (1, 2) != (1, 2, 3) from s3object s limit 1", "|stream InternalError: runtime error: index out of range [2] with length 2"),
        ("select (cast('inf' as float), cast('-inf' as float), 1) from s3object s limit 1", "\"[,,1]\"\n"),
        ("select (1, 2) < (1, 3) from s3object s limit 1", "|stream InternalError: invalid comparison operator for boolean arguments"),
        ("select s.id is 1, s.id is not 1, s.id is null, s.id is not null, s.id is missing, s.id is not missing from s3object s limit 1", "true,false,false,true,false,true\n"),
        ("select missing is missing, missing is null, null is missing, missing is not missing, missing = missing from s3object s limit 1", "true,true,false,false,true\n"),
        ("select s.name from s3object s where s.name = true", "|stream InternalError: Could not convert []byte{0x61, 0x6c, 0x69, 0x63, 0x65} to a boolean"),
        ("select s.name from s3object s where s.score > 5", "alice\nbob\ncarol\n"),
        ("select s.name from s3object s where s.score = 10.5 and s.score >= 10.5 and s.score <= 10.5 and s.score != 1", "alice\n"),
        ("select 1.5 != 2.5, 2.5 >= 2.5, 2.5 > 2.5, 1.5 < 1.5, 1 != 1, 1 >= 2, 1 > 2, 1 <= 1 from s3object s limit 1", "true,true,false,false,false,false,false,true\n"),
        ("select 'a' != 'b', 'a' != 'a', 'a' >= 'b', 'b' > 'a', 'a' <= 'a', 'a' < 'a' from s3object s limit 1", "true,false,false,true,true,false\n"),
        ("select true = true, true != true, true = false from s3object s limit 1", "true,false,false\n"),
        ("select true < false from s3object s limit 1", "|stream InternalError: invalid comparison operator for boolean arguments"),
        ("select missing = 1, missing != 1 from s3object s limit 1", "false,true\n"),
        ("select missing < 1 from s3object s limit 1", "|stream InternalError: invalid comparison operator for boolean arguments"),
        ("select cast('2020-01-02T' as timestamp) < cast('2020-01-03T' as timestamp), cast('2020-01-02T' as timestamp) <= cast('2020-01-02T' as timestamp), cast('2020-01-02T' as timestamp) > cast('2020-01-03T' as timestamp), cast('2020-01-02T' as timestamp) >= cast('2020-01-03T' as timestamp), cast('2020-01-02T' as timestamp) = cast('2020-01-02T' as timestamp), cast('2020-01-02T' as timestamp) != cast('2020-01-02T' as timestamp) from s3object s limit 1", "true,true,false,false,true,false\n"),
        ("select cast('2020-01-02T' as timestamp) = 1, cast('2020-01-02T' as timestamp) != 1 from s3object s limit 1", "false,true\n"),
        ("select cast('2020-01-02T' as timestamp) < 1 from s3object s limit 1", "|stream InternalError: invalid comparison operator for boolean arguments"),
        ("select s.id = 'x' from s3object s limit 1", "false\n"),
        ("select s.id = true from s3object s limit 1", "true\n"),
        ("select s.id = (1, 2) from s3object s limit 1", "|stream InternalError: cannot compare values of different types"),
        ("select s.id = null from s3object s limit 1", "|stream InternalError: cannot compare values of different types"),
    ];
    check("comparisons", PEOPLE, CSV_USE, CSV_OUT, table).await;
}

#[tokio::test]
async fn arithmetic_errors_and_literals() {
    let table: Table = &[
        ("select s.score / 0 from s3object s limit 1", "|stream InternalError: cannot divide by 0"),
        ("select s.score % 0 from s3object s limit 1", "|stream InternalError: cannot divide by 0"),
        ("select s.id % 0 from s3object s limit 1", "|stream InternalError: cannot divide by 0"),
        ("select 7.5 % 2, 7 % 2, 7.5 / 2, 5 / 2, -5 % 3, - 3 + 1 from s3object s limit 1", "1.5,1,3.75,2,-2,-2\n"),
        ("select 9223372036854775807, 9223372036854775808, 99999999999999999999, 1.5e3, 1.0e2, 2.0E1, .5 from s3object s limit 1", "9.223372036854776e+18,9.223372036854776e+18,1e+20,1500,100,20,0.5\n"),
        ("select 9223372036854775807 + 1, 9223372036854775807 * 2, -9223372036854775807 - 10 from s3object s limit 1", "9.223372036854776e+18,1.8446744073709552e+19,-9.223372036854776e+18\n"),
        ("select -s.id, -s.score, -s.name from s3object s limit 1", "|stream InternalError: cannot perform arithmetic on mismatched types"),
        ("select -'a' from s3object s limit 1", "|stream InternalError: cannot perform arithmetic on mismatched types"),
        ("select s.id from s3object s limit 9223372036854775808", "|reject InvalidQuery: Limit value must be a positive integer"),
        ("select s.id from s3object s limit 1.5", "|reject InvalidQuery: Limit value must be a positive integer"),
        ("select s.id from s3object s limit 'a'", "|reject InvalidQuery: Limit value must be a positive integer"),
        ("select s.id from s3object s limit 9223372036854775807", "|reject InvalidQuery: Limit value must be a positive integer"),
        ("select s.id + s.name from s3object s limit 1", "|stream InvalidDataType: The SQL expression contains an invalid data type."),
        ("select 'a' + 1 from s3object s limit 1", "|stream InvalidDataType: The SQL expression contains an invalid data type."),
        ("select true + 1 from s3object s limit 1", "|stream InvalidDataType: The SQL expression contains an invalid data type."),
        ("select 1 <> 2 from s3object s limit 1", "|stream InternalError: invalid arithmetic operator"),
        ("select 1 + null from s3object s limit 1", "|stream InvalidDataType: The SQL expression contains an invalid data type."),
    ];
    check("arithmetic", PEOPLE, CSV_USE, CSV_OUT, table).await;
}

#[tokio::test]
async fn floats_and_typed_values_in_every_output() {
    let table: Table = &[
        ("select cast('nan' as float), cast('inf' as float), cast('-inf' as float), cast('0' as float), cast('-0' as float) from s3object s limit 1", "NaN,+Inf,-Inf,0,-0\n"),
        ("select (cast('nan' as float), 1) from s3object s limit 1", "\"[,1]\"\n"),
        ("select (1, true, 'x', cast('2020-01-02T03:04:05Z' as timestamp), s.id, null, 1.5) from s3object s limit 1", "\"[1,true,\"\"x\"\",\"\"2020-01-02T03:04:05Z\"\",1,null,1.5]\"\n"),
        ("select cast('2020-01-02T03:04:05.5+01:00' as timestamp), cast('2020-01-02T03:04Z' as timestamp) from s3object s limit 1", "2020-01-02T03:04:05.5+01:00,2020-01-02T03:04Z\n"),
        ("select 1.0 * 1000000000000000000000, 1.0 * 0.0000001, 123456789012.0 * 1 from s3object s limit 1", "1e+21,1e-07,1.23456789012e+11\n"),
    ];
    check("typed csv", PEOPLE, CSV_USE, CSV_OUT, table).await;
    let json: Table = &[
        ("select cast('nan' as float) as n, cast('inf' as float) as i, (cast('nan' as float), 1) as a from s3object s limit 1", "{\"n\":null,\"i\":null,\"a\":[null,1]}\n"),
        ("select (1, true, 'x', cast('2020-01-02T03:04:05Z' as timestamp), s.id, s.name, s.score, null, 1.5, (1, 2)) as a from s3object s limit 1", "{\"a\":[1,true,\"x\",\"2020-01-02T03:04:05Z\",1,null,10.5,null,1.5,[1,2]]}\n"),
        ("select (cast('nan' as float), 1) from s3object s limit 1", "{\"_1\":[null,1]}\n"),
    ];
    check("typed json", PEOPLE, CSV_USE, JSON_OUT, json).await;
}

#[tokio::test]
async fn like_with_nul_characters_in_the_pattern() {
    let object = "{\"one\":\"\\u0000\",\"lead\":\"\\u0000a\",\"pct\":\"a\\u0000%\",\"two\":\"\\u0000\\u0000\",\"under\":\"a\\u0000_\",\"mid\":\"a\\u0000a\",\"last\":\"ab\\u0000\",\"text\":\"a%\",\"nul\":\"\\u0000\"}\n";
    let table: Table = &[
        ("select 'x' like s.one from s3object s", "|stream InternalError: Malformed escape sequence in LIKE clause"),
        ("select 'x' like s.lead from s3object s", "|stream InternalError: Malformed escape sequence in LIKE clause"),
        ("select 'a%' like s.pct from s3object s", "true\n"),
        ("select s.nul like s.two from s3object s", "true\n"),
        ("select 'a_' like s.under from s3object s", "true\n"),
        ("select 'aa' like s.mid from s3object s", "|stream InternalError: Malformed escape sequence in LIKE clause"),
        ("select 'ab' like s.last from s3object s", "|stream InternalError: Malformed escape sequence in LIKE clause"),
        ("select s.text like s.pct from s3object s", "true\n"),
    ];
    check("like nul", object, JSON_LINES, CSV_OUT, table).await;
}

#[tokio::test]
async fn like_matching_corners() {
    let table: Table = &[
        ("select '' like '_', 'a' like '_', 'a' like 'a_', 'a' like '__', 'abc' like 'a%c', 'abc' like '%b%', 'abc' like 'ab%', 'abc' like '%' from s3object s limit 1", "false,true,false,false,true,true,true,true\n"),
        ("select 'abc' like 'x%', 'abc' like '%x', 'abc' like '%x%', 'abc' like 'a_c', 'abc' like '_x_', 'abc' like 'abcd' from s3object s limit 1", "false,false,false,true,false,false\n"),
        ("select 'abc' like '', '' like '', '' like '%', 'a%b' like 'a%b', 'aXXb' like 'a%b', 'b' like '%a%b' from s3object s limit 1", "false,true,true,true,true,false\n"),
        ("select 'é' like '_', 'éa' like '_a', 'aé' like 'a_', 'a' like 'é' from s3object s limit 1", "true,true,true,false\n"),
        ("select 1 like 'a' from s3object s limit 1", "|stream LikeInvalidInputs: Invalid argument given to the LIKE clause in the SQL expression."),
        ("select 'a' like 1 from s3object s limit 1", "|stream LikeInvalidInputs: Invalid argument given to the LIKE clause in the SQL expression."),
        ("select 'a' like 'a' escape 1 from s3object s limit 1", "|stream LikeInvalidInputs: Invalid argument given to the LIKE clause in the SQL expression."),
        ("select s.id like '1', s.id like s.id, s.id not like '2' from s3object s limit 1", "true,true,true\n"),
    ];
    check("like", PEOPLE, CSV_USE, CSV_OUT, table).await;
}

#[tokio::test]
async fn functions_on_null_and_the_wrong_types() {
    let table: Table = &[
        ("select coalesce(null, 1), coalesce(null, null), coalesce(missing, 2), coalesce(3), coalesce(s.id, 4) from s3object s limit 1", "1,,,3,1\n"),
        ("select coalesce() from s3object s limit 1", "|reject InvalidQuery: COALESCE needs at least one argument"),
        ("select s.name from s3object s where s.name liKe 'a%'", "alice\n"),
        ("select s.name from s3object s where s.name li\u{212a}e 'a%'", "alice\n"),
        ("select s.name from s3object s where s.name like 'a%' eſcape '!'", "alice\n"),
        ("select nullif(null, 1), nullif(1, null), nullif(1, 2), nullif(1, 1), nullif(s.id, 1), nullif('a', 'b') from s3object s limit 1", ",1,1,1,1,a\n"),
        ("select nullif(s.name, 1) from s3object s limit 1", "|stream InternalError: Could not convert []byte{0x61, 0x6c, 0x69, 0x63, 0x65} to a number"),
        ("select nullif(1) from s3object s limit 1", "|reject InvalidQuery: NULLIF needs exactly 2 arguments"),
        ("select upper(s.name, s.name) from s3object s limit 1", "|reject InvalidQuery: UPPER needs exactly 2 arguments"),
        ("select lower() from s3object s limit 1", "|reject InvalidQuery: LOWER needs exactly 2 arguments"),
        ("select char_length() from s3object s limit 1", "|reject InvalidQuery: CHAR_LENGTH needs exactly 2 arguments"),
        ("select character_length(1, 2) from s3object s limit 1", "|reject InvalidQuery: CHARACTER_LENGTH needs exactly 2 arguments"),
        ("select utcnow(1) from s3object s limit 1", "|reject InvalidQuery: UTCNOW() takes no arguments"),
        ("select lower(true) from s3object s limit 1", "|stream IncorrectSqlFunctionArgumentType: Incorrect type of arguments in function call."),
        ("select char_length(1) from s3object s limit 1", "|stream IncorrectSqlFunctionArgumentType: Incorrect type of arguments in function call."),
        ("select substring('abc', 1, 5), substring('abc', 5), substring('abc' from 2), substring('abc' from -3 for 2), substring('abc', 2, 0), substring('äbc', 1, 1) from s3object s limit 1", "abc,,bc,ab,,ä\n"),
        ("select substring('abc' from 1 for 'x') from s3object s limit 1", "|stream IncorrectSqlFunctionArgumentType: Incorrect type of arguments in function call."),
        ("select substring('abc', 1, -1) from s3object s limit 1", "|stream IncorrectSqlFunctionArgumentType: Incorrect type of arguments in function call."),
        ("select substring('abc', 1.5) from s3object s limit 1", "|stream IncorrectSqlFunctionArgumentType: Incorrect type of arguments in function call."),
        ("select substring('abc' from 1 for s.id) from s3object s limit 1", "a\n"),
        ("select substring(s.name from utcnow()) from s3object s limit 1", "|stream IncorrectSqlFunctionArgumentType: Incorrect type of arguments in function call."),
        ("select trim(1) from s3object s limit 1", "|stream InternalError: TRIM() received a non-string argument"),
        ("select trim(' a ') from s3object s limit 1", "a\n"),
        ("select trim(BOTH ' ' from '  a  '), trim(LEADING from '  a  '), trim(TRAILING 'ab' from 'xaabb') from s3object s limit 1", "a,a  ,x\n"),
        ("select trim(LEADING 'x' from 1) from s3object s limit 1", "|stream InternalError: TRIM() received a non-string argument"),
    ];
    check("functions", PEOPLE, CSV_USE, CSV_OUT, table).await;
}

const CASTS_TABLE: Table<'static> = &[
    ("select cast(1 as int), cast(1 as float), cast('1.5' as float), cast(5 as string), cast(true as bool), cast(2.5 as float), cast('x' as string) from s3object s limit 1", "1,1,1.5,5,true,2.5,x\n"),
    ("select cast(cast('2020-01-02T' as timestamp) as timestamp) from s3object s limit 1", "2020-01-02T\n"),
    ("select cast(cast('2020-01-02T' as timestamp) as string) from s3object s limit 1", "|stream InternalError: Error casting: cannot cast TIMESTAMP to string type"),
    ("select cast(cast('2020-01-02T' as timestamp) as int) from s3object s limit 1", "|stream InternalError: Cannot cast from TIMESTAMP to INT"),
    ("select cast(cast('2020-01-02T' as timestamp) as float) from s3object s limit 1", "|stream InternalError: Cannot cast from TIMESTAMP to FLOAT"),
    ("select cast(cast('2020-01-02T' as timestamp) as bool) from s3object s limit 1", "|stream InternalError: Error casting: cannot cast %v to Bool"),
    ("select cast(null as int) from s3object s limit 1", "|stream InternalError: Cannot cast from NULL to INT"),
    ("select cast(null as float) from s3object s limit 1", "|stream InternalError: Cannot cast from NULL to FLOAT"),
    ("select cast(null as string) from s3object s limit 1", "NULL\n"),
    ("select cast(null as bool) from s3object s limit 1", "|stream InternalError: Error casting: cannot cast %v to Bool"),
    ("select cast(null as timestamp) from s3object s limit 1", "|stream InternalError: Error casting: cannot cast NULL to Timestamp type"),
    ("select cast(missing as int) from s3object s limit 1", "|stream InternalError: Cannot cast from MISSING to INT"),
    ("select cast(missing as string) from s3object s limit 1", "|stream InternalError: Error casting: cannot cast MISSING to string type"),
    ("select cast((1, 2) as int) from s3object s limit 1", "|stream InternalError: Cannot cast from ARRAY to INT"),
    ("select cast((1, 2) as float) from s3object s limit 1", "|stream InternalError: Cannot cast from ARRAY to FLOAT"),
    ("select cast((1, 2) as string) from s3object s limit 1", "|stream InternalError: Error casting: cannot cast ARRAY to string type"),
    ("select cast((1, 2) as bool) from s3object s limit 1", "|stream InternalError: Error casting: cannot cast %v to Bool"),
    ("select cast((1, 2) as timestamp) from s3object s limit 1", "|stream InternalError: Error casting: cannot cast ARRAY to Timestamp type"),
    ("select cast(1.5 as timestamp) from s3object s limit 1", "|stream InternalError: Error casting: cannot cast FLOAT to Timestamp type"),
    ("select cast(true as timestamp) from s3object s limit 1", "|stream InternalError: Error casting: cannot cast BOOL to Timestamp type"),
    ("select cast('a' as float) from s3object s limit 1", "|stream InternalError: Error casting: could not parse as float"),
    ("select cast(' 1e2 ' as float) from s3object s limit 1", "100\n"),
    ("select cast('7' as int) from s3object s limit 1", "7\n"),
    ("select cast(1.0e2 as int) from s3object s limit 1", "100\n"),
    ("select cast(' 7 ' as int) from s3object s limit 1", "7\n"),
    ("select cast(' ' as int) from s3object s limit 1", "|stream InternalError: Error casting: could not parse as int"),
    ("select cast(' -3.7 ' as int) from s3object s limit 1", "-3\n"),
    ("select cast(s.id as int), cast(s.score as float), cast(s.flag as bool), cast(s.id as string) from s3object s limit 1", "1,10.5,true,1\n"),
    ("select cast(s.id as bool) from s3object s limit 1", "|stream InternalError: Error casting: cannot cast to Bool"),
];

#[tokio::test]
async fn casts_of_every_type() {
    check("casts", PEOPLE, CSV_USE, CSV_OUT, CASTS_TABLE).await;
}

const DATES_TABLE: Table<'static> = &[
    ("select extract(year from '2020-01-02T'), extract(month from '2020-03-02T'), extract(day from s.joined), extract(hour from s.joined) from s3object s where s.id = '1'", "2020,3,2,3\n"),
    ("select extract(year from s.joined) from s3object s where s.id = '2'", "2021\n"),
    ("select extract(timezone_hour from '2020-01-02T03:04:05-07:30'), extract(timezone_minute from '2020-01-02T03:04:05-07:30') from s3object s limit 1", "-7,-30\n"),
    ("select date_add(day, 1, '2020-01-02T'), date_add(year, 2, s.joined), date_add(month, -14, s.joined), date_add(hour, 25, s.joined), date_add(minute, 61, s.joined), date_add(second, 61, s.joined) from s3object s where s.id = '1'", "2020-01-03T,2022-01-02T03:04:05Z,2018-11-02T03:04:05Z,2020-01-03T04:04:05Z,2020-01-02T04:05:05Z,2020-01-02T03:05:06Z\n"),
    ("select date_add(day, '1', '2020-01-02T') from s3object s limit 1", "|stream InternalError: QUANTITY must be a numeric argument to DATE_ADD()"),
    ("select date_add(day, 1.9, '2020-01-02T') from s3object s limit 1", "2020-01-03T\n"),
    ("select date_add(year, 300000, '2020-01-02T') from s3object s limit 1", "|stream InternalError: DATE_ADD() result is out of the range of timestamps"),
    ("select date_add(year, -300000, '2020-01-02T') from s3object s limit 1", "|stream InternalError: DATE_ADD() result is out of the range of timestamps"),
    ("select date_add(month, 99999999999, '2020-01-02T') from s3object s limit 1", "|stream InternalError: DATE_ADD() result is out of the range of timestamps"),
    ("select date_add(day, 99999999999, '2020-01-02T') from s3object s limit 1", "|stream InternalError: DATE_ADD() result is out of the range of timestamps"),
    ("select date_add(hour, 9999999999999999, '2020-01-02T') from s3object s limit 1", "|stream InternalError: DATE_ADD() result is out of the range of timestamps"),
    ("select date_add(minute, 9999999999999999, '2020-01-02T') from s3object s limit 1", "|stream InternalError: DATE_ADD() result is out of the range of timestamps"),
    ("select date_add(second, 9999999999999999, '2020-01-02T') from s3object s limit 1", "|stream InternalError: DATE_ADD() result is out of the range of timestamps"),
    ("select date_add(day, 1, 5) from s3object s limit 1", "|stream InternalError: DATE_ADD() expects a timestamp argument"),
    ("select date_diff(day, '2020-01-01T', '2020-01-03T'), date_diff(year, '2018-06-01T', '2020-06-01T'), date_diff(year, '2020-06-01T', '2018-06-02T'), date_diff(month, s.joined, '2022-01-01T') from s3object s where s.id = '1'", "2,2,-1,24\n"),
    ("select date_diff(day, cast('2018T' as timestamp), 1) from s3object s limit 1", "|stream InternalError: DATE_DIFF() expects two timestamp arguments"),
    ("select date_diff(day, 1, cast('2018T' as timestamp)) from s3object s limit 1", "|stream InternalError: DATE_DIFF() expects two timestamp arguments"),
    ("select extract(year from null) from s3object s limit 1", "|stream InternalError: Expected a timestamp argument"),
    ("select extract(year from missing) from s3object s limit 1", "|stream InternalError: Expected a timestamp argument"),
    ("select extract(year from cast('2020-02-30T' as timestamp)) from s3object s limit 1", "|stream InternalError: parsing time \"2020-02-30T\" as \"2006-01-02T15:04:05.999999999Z07:00\": cannot parse \"\" as \"15\""),
    ("select cast('2020-13-01T' as timestamp) from s3object s limit 1", "|stream InternalError: parsing time \"2020-13-01T\": month out of range"),
    ("select cast('2020-12-31T24:00:00Z' as timestamp) from s3object s limit 1", "|stream InternalError: parsing time \"2020-12-31T24:00:00Z\": hour out of range"),
    ("select cast('2020-12-31T23:60:00Z' as timestamp) from s3object s limit 1", "|stream InternalError: parsing time \"2020-12-31T23:60:00Z\": minute out of range"),
    ("select cast('2020-12-31T23:59:60Z' as timestamp) from s3object s limit 1", "|stream InternalError: parsing time \"2020-12-31T23:59:60Z\": second out of range"),
    ("select cast('2020-12-31T23:59:59.1234567891Z' as timestamp) from s3object s limit 1", "2020-12-31T23:59:59.123456789Z\n"),
    ("select cast('2020-12-31T23:59:59,5Z' as timestamp) from s3object s limit 1", "2020-12-31T23:59:59.5Z\n"),
    ("select cast('2020-12-31T23:59:59.Z' as timestamp) from s3object s limit 1", "|stream InternalError: parsing time \"2020-12-31T23:59:59.Z\" as \"2006-01-02T15:04:05.999999999Z07:00\": cannot parse \".Z\" as \"Z07:00\""),
    ("select cast('2020-12-31T23:59:59.5Z' as timestamp) from s3object s limit 1", "2020-12-31T23:59:59.5Z\n"),
    ("select cast('2020-12-31T23:59:59,Z' as timestamp) from s3object s limit 1", "|stream InternalError: parsing time \"2020-12-31T23:59:59,Z\" as \"2006-01-02T15:04:05.999999999Z07:00\": cannot parse \",Z\" as \"Z07:00\""),
    ("select cast('2020-12-31T23:59:59.5' as timestamp) from s3object s limit 1", "|stream InternalError: parsing time \"2020-12-31T23:59:59.5\" as \"2006-01-02T15:04:05.999999999Z07:00\": cannot parse \"\" as \"Z07:00\""),
    ("select cast('2020-12-31T23:59:59+25:00' as timestamp) from s3object s limit 1", "|stream InternalError: parsing time \"2020-12-31T23:59:59+25:00\": time zone offset out of range"),
    ("select cast('2020-12-31T23:59:59+23:61' as timestamp) from s3object s limit 1", "|stream InternalError: parsing time \"2020-12-31T23:59:59+23:61\": time zone offset out of range"),
    ("select cast('2020-12-31T23:59:59+2300' as timestamp) from s3object s limit 1", "|stream InternalError: parsing time \"2020-12-31T23:59:59+2300\" as \"2006-01-02T15:04:05.999999999Z07:00\": cannot parse \"+2300\" as \"Z07:00\""),
    ("select cast('2020-12-31T23:59:59+23:00' as timestamp), cast('2020-12-31T23:59:59-00:30' as timestamp) from s3object s limit 1", "2020-12-31T23:59:59+23:00,2020-12-31T23:59:59-00:30\n"),
    ("select cast('2020-12-31 23:59:59Z' as timestamp) from s3object s limit 1", "|stream InternalError: parsing time \"2020-12-31 23:59:59Z\" as \"2006-01-02T15:04:05.999999999Z07:00\": cannot parse \" 23:59:59Z\" as \"T\""),
    ("select cast('2020-12-31T23Z' as timestamp) from s3object s limit 1", "|stream InternalError: parsing time \"2020-12-31T23Z\" as \"2006-01-02T15:04:05.999999999Z07:00\": cannot parse \"Z\" as \":\""),
    ("select cast('2020-12-31T23:00Z' as timestamp) from s3object s limit 1", "2020-12-31T23:00Z\n"),
    ("select cast('2020-12T' as timestamp) from s3object s limit 1", "2020-12T\n"),
    ("select cast('2020-12-31T23:00:00Z' as timestamp) from s3object s limit 1", "2020-12-31T23:00Z\n"),
    ("select cast('2020-12-31T00:00:01Z' as timestamp) from s3object s limit 1", "2020-12-31T00:00:01Z\n"),
    ("select cast('2020-12-31T00:01Z' as timestamp) from s3object s limit 1", "2020-12-31T00:01Z\n"),
    ("select cast('2020-12-31T00:00+00:00' as timestamp) from s3object s limit 1", "2020-12-31T\n"),
    ("select cast('2020-12-31T00:00-01:00' as timestamp) from s3object s limit 1", "2020-12-31T00:00-01:00\n"),
    ("select cast('2020-12-31T00:00+01:30' as timestamp) from s3object s limit 1", "2020-12-31T00:00+01:30\n"),
    ("select cast('2020-12-31T00:00Z+01:30' as timestamp) from s3object s limit 1", "|stream InternalError: parsing time \"2020-12-31T00:00Z+01:30\" as \"2006-01-02T15:04:05.999999999Z07:00\": cannot parse \"Z+01:30\" as \":\""),
    ("select cast('2020-12-31T00:00+0' as timestamp) from s3object s limit 1", "|stream InternalError: parsing time \"2020-12-31T00:00+0\" as \"2006-01-02T15:04:05.999999999Z07:00\": cannot parse \"+0\" as \":\""),
    ("select cast('2020-12-31T00:00+01:' as timestamp) from s3object s limit 1", "|stream InternalError: parsing time \"2020-12-31T00:00+01:\" as \"2006-01-02T15:04:05.999999999Z07:00\": cannot parse \"+01:\" as \":\""),
    ("select cast('2020-12-31T00:00+01:3' as timestamp) from s3object s limit 1", "|stream InternalError: parsing time \"2020-12-31T00:00+01:3\" as \"2006-01-02T15:04:05.999999999Z07:00\": cannot parse \"+01:3\" as \":\""),
];

#[tokio::test]
async fn dates_given_as_text() {
    check("dates", PEOPLE, CSV_USE, CSV_OUT, DATES_TABLE).await;
}

#[tokio::test]
async fn timestamps_in_json_output_and_the_clock() {
    let table: Table = &[
        ("select cast('2020-01-02T03:04:05.123456789Z' as timestamp), cast('2020-01-02T' as timestamp), cast('2020-01-02T03:04:05+05:30' as timestamp) from s3object s limit 1", "{\"_1\":\"2020-01-02T03:04:05.123456789Z\",\"_2\":\"2020-01-02T\",\"_3\":\"2020-01-02T03:04:05+05:30\"}\n"),
        ("select utcnow() > cast('2000T' as timestamp), utcnow() < cast('3000T' as timestamp) from s3object s limit 1", "{\"_1\":true,\"_2\":true}\n"),
    ];
    check("timestamps", PEOPLE, CSV_USE, JSON_OUT, table).await;
}

#[tokio::test]
async fn columns_without_names_and_odd_statements() {
    let table: Table = &[
        ("select s._1 + 1, s._2 from s3object s where s._1 = '1'", "2,alice\n"),
        ("select s.\"_1\", s.\"x\"\"y\" from s3object s limit 1", "|stream InternalError: column x\"y not found"),
        ("select \"S3OBJECT\".id from s3object limit 1", "|stream InternalError: column id not found"),
        ("select S.id from s3object s limit 1", "|reject InvalidQuery: A provided keypath is invalid"),
        ("select s.id from S3Object[*] s limit 1", "|stream InternalError: column id not found"),
        ("select s.id from s3object[0] s limit 1", "|reject BadTableName: The table name is not supported: keypath table name is invalid - please check the service documentation"),
        ("select s.id from s3object.a s limit 1", "|reject BadTableName: The table name is not supported: keypath table name is invalid - please check the service documentation"),
        ("select s.id from s3object[*].a[*] s limit 1", "|stream DataSourcePathUnsupported: Data source: path not supported"),
        ("select s.id from nothing s limit 1", "|reject BadTableName: The table name is not supported: table name must be `s3object`"),
        ("select s.id as 'it''s' from s3object s limit 1", "|stream InternalError: column id not found"),
    ];
    check("odd statements", PEOPLE, CSV_NONE, CSV_OUT, table).await;
}
