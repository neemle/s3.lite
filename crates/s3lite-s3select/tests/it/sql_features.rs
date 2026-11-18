//! The SQL subset through requests: every operator, function and aggregate of the engine on small CSV and JSON objects,
//! the answers and the errors (in the stream or as a refused request). One table per object; a failing table lists all of
//! its differing cases at once.
use crate::support::{request, run, Outcome, CSV_OUT};

pub(crate) const CSV_USE: &str = "<CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV>";
pub(crate) const CSV_NONE: &str = "<CSV/>";
pub(crate) const JSON_LINES: &str = "<JSON><Type>LINES</Type></JSON>";
pub(crate) const JSON_DOCUMENT: &str = "<JSON><Type>DOCUMENT</Type></JSON>";
pub(crate) const JSON_OUT: &str = "<JSON/>";

pub(crate) const PEOPLE: &str = "id,name,score,flag,joined,note\n1,alice,10.5,true,2020-01-02T03:04:05Z,Hello World\n2,bob,20,false,2021-05-06T,  padded  \n3,carol,30,true,2022T,UPPER lower\n";

pub(crate) const DOCUMENTS: &str = "{\"id\":1,\"name\":\"alice\",\"tags\":[\"a\",\"b\",{\"deep\":[1,2]}],\"nested\":{\"x\":{\"y\":5}},\"nil\":null,\"flag\":true,\"f\":1.5}\n\
{\"id\":2,\"name\":\"bob\",\"tags\":[],\"nested\":{\"x\":{\"y\":6}},\"flag\":false,\"f\":2}\n";

fn escape(sql: &str) -> String {
    sql.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The outcome in one text: the records, then `|stream code: message` for an error in the stream or `|reject code: message`
/// for a refused request.
fn render(outcome: &Outcome) -> String {
    let mut text = outcome.records.clone();
    if let Some((code, message)) = &outcome.stream_error {
        text.push_str(&format!("|stream {code}: {message}"));
    }
    if let Some((code, message)) = &outcome.request_error {
        text.push_str(&format!("|reject {code}: {message}"));
    }
    text
}

/// (sql, expected outcome)
pub(crate) type Table<'a> = &'a [(&'a str, &'a str)];

pub(crate) async fn check(label: &str, object: &str, input: &str, output: &str, table: Table<'_>) {
    let mut differing = Vec::new();
    for (sql, expected) in table {
        let outcome = run(object.as_bytes(), &request(&escape(sql), input, output)).await;
        let got = render(&outcome);
        if got != *expected {
            differing.push(format!("{sql}\n   want: {expected:?}\n   got : {got:?}"));
        }
    }
    assert!(differing.is_empty(), "{label}: {} of {} queries differ:\n{}", differing.len(), table.len(), differing.join("\n"));
}

#[tokio::test]
async fn arithmetic_and_comparisons_on_csv() {
    let table: Table = &[
        ("select s.id + 1, s.id * 2, s.id - 1, s.id % 2 from s3object s where s.id = '3'", "4,6,2,1\n"),
        ("select s.score / 4 from s3object s where s.id = '1'", "2.625\n"),
        ("select s.id / 2 from s3object s where s.id = '3'", "1\n"),
        ("select s.score % 4 from s3object s where s.id = '1'", "2.5\n"),
        ("select 1 + 2 * 3, (1 + 2) * 3, 7 % 4, 2.5 * 2 from s3object s where s.id = '1'", "7,9,3,5\n"),
        ("select s.id / 0 from s3object s where s.id = '1'", "|stream InternalError: cannot divide by 0"),
        ("select s.name + 1 from s3object s", "|stream InvalidDataType: The SQL expression contains an invalid data type."),
        ("select s.id from s3object s where s.id >= 2 and s.id <= 3 and not (s.id = 3)", "2\n"),
        ("select s.id from s3object s where s.id = 1 or s.id = 3", "1\n3\n"),
        ("select s.name from s3object s where s.id between 2 and 3", "bob\ncarol\n"),
        ("select s.name from s3object s where s.id not between 2 and 3", "alice\n"),
        ("select s.name from s3object s where s.name in ('alice', 'carol')", "alice\ncarol\n"),
        ("select s.name from s3object s where s.id in (1, 3)", "alice\ncarol\n"),
        ("select s.name from s3object s where s.name not in ('alice', 'carol')", "|reject ParseSelectFailure: 1:48: unexpected token \"in\" (expected \"LIKE\")"),
        ("select s.name from s3object s where s.name like 'a%'", "alice\n"),
        ("select s.name from s3object s where s.name like '%o%'", "bob\ncarol\n"),
        ("select s.name from s3object s where s.name like '_ob'", "bob\n"),
        ("select s.name from s3object s where s.name like 'c_r_l'", "carol\n"),
        ("select s.name from s3object s where s.name like '%l'", "carol\n"),
        ("select s.name from s3object s where s.name not like 'a%'", "bob\ncarol\n"),
        ("select s.name from s3object s where s.name like 'a%' escape '!'", "alice\n"),
        ("select s.name from s3object s where s.name like 'a%' escape 'ab'", "|stream LikeInvalidInputs: Invalid argument given to the LIKE clause in the SQL expression."),
        ("select s.name from s3object s where s.name like 1", "|stream LikeInvalidInputs: Invalid argument given to the LIKE clause in the SQL expression."),
        ("select s.name from s3object s where s.flag = true", "alice\ncarol\n"),
        ("select s.name from s3object s where true", "alice\nbob\ncarol\n"),
        ("select s.name from s3object s where s.id = 'x'", ""),
        ("select s.name from s3object s where s.name > 5", "|stream InternalError: Could not convert []byte{0x61, 0x6c, 0x69, 0x63, 0x65} to a number"),
        ("select s.name from s3object s where (s.id = 1) < (s.id = 2)", "|stream InternalError: invalid comparison operator for boolean arguments"),
        ("select s.name from s3object s where (1, 2) = (1, 2)", "alice\nbob\ncarol\n"),
        ("select s.name from s3object s where (1, 2) <> (1, 3)", "|stream InternalError: invalid arithmetic operator"),
        ("select s.name from s3object s where (1, 2) < (1, 3)", "|stream InternalError: invalid comparison operator for boolean arguments"),
        ("select s.name from s3object s where 1 = 'a'", ""),
        ("select s.name from s3object s where 1 = 1.0000001", "alice\nbob\ncarol\n"),
        ("select s.name from s3object s where 2 > 1.5 and 1.5 < 2 and 'a' < 'b' and 'b' >= 'b'", "alice\nbob\ncarol\n"),
        ("select s.name from s3object s where 1 <> 1.1", "|stream InternalError: invalid arithmetic operator"),
        ("select s.name from s3object s where s.id", "|stream InternalError: WHERE expression did not return bool"),
    ];
    check("arithmetic", PEOPLE, CSV_USE, CSV_OUT, table).await;
}

#[tokio::test]
async fn functions_on_csv() {
    let table: Table = &[
        ("select upper(s.name), lower(s.note), char_length(s.name), character_length(s.note) from s3object s where s.id = '1'", "ALICE,hello world,5,11\n"),
        ("select substring(s.name from 2 for 3), substring(s.name, 2), substring(s.name from 10) from s3object s where s.id = '1'", "lic,lice,\n"),
        ("select substring(s.name, 2, 2), substring(s.name from 0) from s3object s where s.id = '1'", "li,alice\n"),
        ("select substring(s.name from 1 for -1) from s3object s", "|stream IncorrectSqlFunctionArgumentType: Incorrect type of arguments in function call."),
        ("select substring(s.name from 'x') from s3object s", "|stream IncorrectSqlFunctionArgumentType: Incorrect type of arguments in function call."),
        ("select substring(1 from 1) from s3object s", "|stream IncorrectSqlFunctionArgumentType: Incorrect type of arguments in function call."),
        ("select trim(s.note) from s3object s where s.id = '2'", "padded\n"),
        ("select trim(leading from s.note) from s3object s where s.id = '2'", "|stream InternalError: Trim argument is invalid - this should not happen"),
        ("select trim(trailing from s.note) from s3object s where s.id = '2'", "|stream InternalError: Trim argument is invalid - this should not happen"),
        ("select trim(both 'x' from 'xxaxx') from s3object s where s.id = '1'", "|stream InternalError: Trim argument is invalid - this should not happen"),
        ("select trim(leading 'x' from 'xxaxx') from s3object s where s.id = '1'", "|stream InternalError: Trim argument is invalid - this should not happen"),
        ("select trim(trailing 'x' from 'xxaxx') from s3object s where s.id = '1'", "|stream InternalError: Trim argument is invalid - this should not happen"),
        ("select trim(LEADING from s.note) from s3object s where s.id = '2'", "padded  \n"),
        ("select trim(TRAILING from s.note) from s3object s where s.id = '2'", "\"  padded\"\n"),
        ("select trim(BOTH 'x' from 'xxaxx') from s3object s where s.id = '1'", "a\n"),
        ("select trim(LEADING 'x' from 'xxaxx') from s3object s where s.id = '1'", "axx\n"),
        ("select trim(TRAILING 'x' from 'xxaxx') from s3object s where s.id = '1'", "xxa\n"),
        ("select trim(both from 1) from s3object s where s.id = '1'", "|stream InternalError: TRIM() received a non-string argument"),
        ("select trim(both 1 from 'a') from s3object s where s.id = '1'", "|stream InternalError: TRIM() received a non-string argument"),
        ("select coalesce(s.nothing, s.name), nullif(s.name, 'bob'), nullif(s.name, 'alice') from s3object s where s.id = '1'", "|stream InternalError: column nothing not found"),
        ("select upper(1) from s3object s where s.id = '1'", "|stream IncorrectSqlFunctionArgumentType: Incorrect type of arguments in function call."),
        ("select lower(s.id), char_length(s.id) from s3object s where s.id = '1'", "1,1\n"),
        ("select to_string(s.id) from s3object s", "|reject InvalidQuery: Function is not yet implemented"),
        ("select to_timestamp(s.id) from s3object s", "|reject InvalidQuery: Function is not yet implemented"),
        ("select extract(year from utcnow()) > 2000 from s3object s limit 1", "true\n"),
    ];
    check("functions", PEOPLE, CSV_USE, CSV_OUT, table).await;
}

#[tokio::test]
async fn casts_on_csv() {
    let table: Table = &[
        ("select cast(s.score as int) from s3object s where s.id = '1'", "10\n"),
        ("select cast(s.id as float), cast(s.id as integer), cast(s.id as string) from s3object s where s.id = '2'", "2,2,2\n"),
        ("select cast(1.5 as string), cast(true as string), cast(' 7 ' as int), cast('2.9' as int), cast(1.9 as int) from s3object s where s.id = '1'", "1.5,true,7,2,1\n"),
        ("select cast(s.flag as bool), cast('TRUE' as bool), cast('false' as bool) from s3object s where s.id = '2'", "false,true,false\n"),
        ("select cast(s.joined as timestamp) from s3object s", "2020-01-02T03:04:05Z\n2021-05-06T\n2022T\n"),
        ("select cast(s.name as int) from s3object s", "|stream InternalError: Error casting: could not parse as int"),
        ("select cast(s.name as float) from s3object s", "|stream InternalError: Error casting: could not parse as float"),
        ("select cast(s.name as bool) from s3object s", "|stream InternalError: Error casting: cannot cast to Bool"),
        ("select cast(true as int) from s3object s", "|stream InternalError: Cannot cast from BOOL to INT"),
        ("select cast(true as float) from s3object s", "|stream InternalError: Cannot cast from BOOL to FLOAT"),
        ("select cast(1 as bool) from s3object s", "|stream InternalError: Error casting: cannot cast %v to Bool"),
        ("select cast(1 as timestamp) from s3object s", "|stream InternalError: Error casting: cannot cast INT to Timestamp type"),
        ("select cast(s.id as timestamp) from s3object s", "|stream InternalError: parsing time \"1\" as \"2006-01-02T15:04:05.999999999Z07:00\": cannot parse \"1\" as \"2006\""),
        ("select cast(s.id as decimal) from s3object s", "|stream InternalError: This cast not yet implemented"),
        ("select cast(s.id as numeric) from s3object s", "|stream InternalError: This cast not yet implemented"),
        ("select s.id from s3object s where cast(s.joined as timestamp) > cast('2021-01-01T' as timestamp)", "2\n3\n"),
        ("select s.id from s3object s where cast(s.joined as timestamp) = cast('2022T' as timestamp)", "3\n"),
    ];
    check("casts", PEOPLE, CSV_USE, CSV_OUT, table).await;
}

#[tokio::test]
async fn timestamp_functions() {
    let table: Table = &[
        ("select extract(year from cast(s.joined as timestamp)), extract(month from cast(s.joined as timestamp)), extract(day from cast(s.joined as timestamp)), extract(hour from cast(s.joined as timestamp)), extract(minute from cast(s.joined as timestamp)), extract(second from cast(s.joined as timestamp)) from s3object s where s.id = '1'", "2020,1,2,3,4,5\n"),
        ("select extract(timezone_hour from cast('2020-01-02T03:04:05+05:30' as timestamp)), extract(timezone_minute from cast('2020-01-02T03:04:05-08:15' as timestamp)) from s3object s limit 1", "5,-15\n"),
        ("select extract(year from 'x') from s3object s limit 1", "|stream InternalError: parsing time \"x\" as \"2006-01-02T15:04:05.999999999Z07:00\": cannot parse \"x\" as \"2006\""),
        ("select extract(year from 1) from s3object s limit 1", "|stream InternalError: Expected a timestamp argument"),
        ("select date_add(year, 1, cast('2020-02-29T' as timestamp)), date_add(month, 1, cast('2020-01-31T' as timestamp)), date_add(day, 2, cast('2020-01-31T' as timestamp)) from s3object s limit 1", "2021-03T,2020-03-02T,2020-02-02T\n"),
        ("select date_add(hour, 1, cast('2020-01-02T03:04Z' as timestamp)), date_add(minute, 90, cast('2020-01-02T03:04Z' as timestamp)), date_add(second, 3600, cast('2020-01-02T03:04Z' as timestamp)) from s3object s limit 1", "2020-01-02T04:04Z,2020-01-02T04:34Z,2020-01-02T04:04Z\n"),
        ("select date_add(year, 'x', cast('2020T' as timestamp)) from s3object s limit 1", "|stream InternalError: QUANTITY must be a numeric argument to DATE_ADD()"),
        ("select date_add(year, 1, 'x') from s3object s limit 1", "|stream InternalError: parsing time \"x\" as \"2006-01-02T15:04:05.999999999Z07:00\": cannot parse \"x\" as \"2006\""),
        ("select date_diff(year, cast('2018-06-01T' as timestamp), cast('2020-05-31T' as timestamp)), date_diff(month, cast('2018-06-01T' as timestamp), cast('2020-05-31T' as timestamp)), date_diff(day, cast('2018-06-01T' as timestamp), cast('2020-05-31T' as timestamp)) from s3object s limit 1", "1,23,730\n"),
        ("select date_diff(hour, cast('2018-06-01T' as timestamp), cast('2018-06-02T' as timestamp)), date_diff(minute, cast('2018-06-01T' as timestamp), cast('2018-06-02T' as timestamp)), date_diff(second, cast('2018-06-01T' as timestamp), cast('2018-06-02T' as timestamp)) from s3object s limit 1", "24,1440,86400\n"),
        ("select date_diff(day, cast('2020-05-31T' as timestamp), cast('2018-06-01T' as timestamp)) from s3object s limit 1", "-730\n"),
        ("select date_diff(day, 'x', cast('2018-06-01T' as timestamp)) from s3object s limit 1", "|stream InternalError: parsing time \"x\" as \"2006-01-02T15:04:05.999999999Z07:00\": cannot parse \"x\" as \"2006\""),
        ("select date_diff(day, cast('2018-06-01T' as timestamp), 'x') from s3object s limit 1", "|stream InternalError: parsing time \"x\" as \"2006-01-02T15:04:05.999999999Z07:00\": cannot parse \"x\" as \"2006\""),
    ];
    check("timestamps", PEOPLE, CSV_USE, CSV_OUT, table).await;
}

#[tokio::test]
async fn aggregates_on_csv() {
    let table: Table = &[
        ("select count(*), count(s.nothing), count(s.id), sum(s.id), avg(s.id), min(s.id), max(s.id) from s3object s", "|stream InternalError: column nothing not found"),
        ("select min(s.score), max(s.score), sum(s.score) from s3object s", "10.5,30,60.5\n"),
        ("select count(*), sum(s.id), avg(s.id), min(s.id), max(s.id) from s3object s where s.id = '99'", "0,0,,,\n"),
        ("select sum(s.name) from s3object s", "|stream InternalError: SUM() requires a numeric argument"),
        ("select count(*) from s3object s where s.id > 1", "2\n"),
        ("select sum(s.id) + 1, max(s.id) * 2, min(s.id) - 1 from s3object s", "7,6,0\n"),
        ("select count(*) from s3object s limit 1", "3\n"),
        ("select s.id from s3object s limit 2", "1\n2\n"),
        ("select sum(s.id), s.name from s3object s", "|reject InvalidQuery: Cannot nest aggregations"),
    ];
    check("aggregates", PEOPLE, CSV_USE, CSV_OUT, table).await;
}

#[tokio::test]
async fn names_aliases_and_stars_on_csv() {
    let table: Table = &[
        ("select s.id as ident, s.name as nm from s3object s limit 1", "{\"ident\":\"1\",\"nm\":\"alice\"}\n"),
        ("select * from s3object s limit 1", "{\"id\":\"1\",\"name\":\"alice\",\"score\":\"10.5\",\"flag\":\"true\",\"joined\":\"2020-01-02T03:04:05Z\",\"note\":\"Hello World\"}\n"),
        ("select s.* from s3object s limit 1", "{\"id\":\"1\",\"name\":\"alice\",\"score\":\"10.5\",\"flag\":\"true\",\"joined\":\"2020-01-02T03:04:05Z\",\"note\":\"Hello World\"}\n"),
        ("select s.\"name\" from s3object s limit 1", "{\"name\":\"alice\"}\n"),
        ("select name from s3object limit 1", "{\"name\":\"alice\"}\n"),
        ("select s._1, s._2 from s3object s limit 1", "{\"_1\":\"1\",\"_2\":\"alice\"}\n"),
        ("select s.nothing from s3object s limit 1", "|stream InternalError: column nothing not found"),
    ];
    check("names", PEOPLE, CSV_USE, JSON_OUT, table).await;
}

#[tokio::test]
async fn positional_columns_without_a_header() {
    let table: Table = &[
        ("select s._1, s._3 from s3object s", "id,score\n1,10.5\n2,20\n3,30\n"),
        ("select count(*) from s3object", "4\n"),
        ("select s._9 from s3object s limit 1", "\n"),
    ];
    check("positional", PEOPLE, CSV_NONE, CSV_OUT, table).await;
}

#[tokio::test]
async fn paths_and_types_on_json_lines() {
    let table: Table = &[
        ("select s.nested.x.y, s.tags[0], s.tags[2].deep[1] from s3object s where s.id = 1", "5,a,2\n"),
        ("select s.nope, s.nil from s3object s limit 1", ",\n"),
        ("select s.tags[*] from s3object s where s.id = 1", "\"[\"\"a\"\",\"\"b\"\",{\"\"deep\"\":[1,2]}]\"\n"),
        ("select s.tags[5] from s3object s where s.id = 1", "\n"),
        ("select s.x.y from s3object[*].nested s", "5\n6\n"),
        ("select s.name from s3object s where s.f > 1.7", "bob\n"),
        ("select s.name from s3object s where s.flag", "alice\n"),
        ("select s.name from s3object s where s.flag = true", "alice\n"),
        ("select s.name from s3object s where s.id <> 1", "|stream InternalError: invalid arithmetic operator"),
        ("select s.name from s3object s where s.id != 1", "bob\n"),
        ("select s.name from s3object s where s.nil is null", "alice\nbob\n"),
        ("select s.name from s3object s where s.f is not null", "alice\nbob\n"),
        ("select s.name from s3object s where s.nope is missing", "alice\nbob\n"),
        ("select sum(s.f), count(s.nil), count(s.nope), max(s.f), min(s.f) from s3object s", "3.5,1,2,2,1.5\n"),
        ("select s.id + s.f, s.f * 2, s.f - 1 from s3object s where s.id = 1", "2.5,3,0.5\n"),
        ("select cast(s.nil as string), cast(s.f as int), cast(s.id as string) from s3object s where s.id = 1", "NULL,1,1\n"),
        ("select s.tags from s3object s where s.id = 2", "[]\n"),
        ("select s.nested.x.z.w from s3object s limit 1", "\n"),
        ("select s.name.first from s3object s limit 1", "|stream InternalError: Cannot look up key in non-object value"),
        ("select s.name[0] from s3object s limit 1", "|stream InternalError: Cannot look up array index in non-array value"),
        ("select s.name[*] from s3object s limit 1", "|stream InternalError: Array wildcard used on non-array value"),
        ("select s.* from s3object[*].name s limit 1", "alice\n"),
    ];
    check("json lines", DOCUMENTS, JSON_LINES, CSV_OUT, table).await;
}

#[tokio::test]
async fn json_output_of_typed_values() {
    let table: Table = &[
        ("select s.id, s.name, s.f, s.flag, s.nil from s3object s", "{\"id\":1,\"name\":\"alice\",\"f\":1.5,\"flag\":true,\"nil\":null}\n{\"id\":2,\"name\":\"bob\",\"f\":2,\"flag\":false}\n"),
        ("select s.tags, s.nested from s3object s where s.id = 1", "{\"tags\":[\"a\",\"b\",{\"deep\":[1,2]}],\"nested\":{\"x\":{\"y\":5}}}\n"),
        ("select s.id + 1 as next, s.name || 'x' as bad from s3object s limit 1", "|reject ParseSelectFailure: 1:33: invalid token '|'"),
        ("select * from s3object s limit 1", "{\"id\":1,\"name\":\"alice\",\"tags\":[\"a\",\"b\",{\"deep\":[1,2]}],\"nested\":{\"x\":{\"y\":5}},\"nil\":null,\"flag\":true,\"f\":1.5}\n"),
    ];
    check("json output", DOCUMENTS, JSON_LINES, JSON_OUT, table).await;
}

#[tokio::test]
async fn json_documents_may_be_arrays_and_numbers_of_every_size() {
    let table: Table = &[
        ("select s.a from s3object[*] s", "\n"),
        ("select count(*) from s3object[*] s", "1\n"),
    ];
    check("json array", "[{\"a\":1},{\"a\":2}]", JSON_DOCUMENT, CSV_OUT, table).await;
    let numbers: Table = &[
        ("select s.big, s.exp, s.neg, s.small from s3object s", "1.2345678901234567e+19,1000,-3,0.0001\n"),
        ("select s.big + 1, s.neg * 2, s.exp / 4 from s3object s", "1.2345678901234567e+19,-6,250\n"),
    ];
    check("json numbers", "{\"big\":12345678901234567890,\"exp\":1e3,\"neg\":-3,\"small\":0.0001}\n", JSON_LINES, CSV_OUT, numbers).await;
}
