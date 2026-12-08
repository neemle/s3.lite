//! What the engine does when a part of a statement cannot be evaluated, a sink or a source fails, or a request is cut short:
//! a failing operand in every place an operand can stand, a panic wherever the records are sent, errors of the source and of
//! the XML. One table per object; a failing table lists all of its differing cases at once.
use crate::sql_features::{check, Table, CSV_NONE, CSV_USE, JSON_LINES, PEOPLE};
use crate::support::{request, run, run_failing, CSV_OUT};

#[tokio::test]
async fn an_operand_that_cannot_be_evaluated_fails_the_statement_wherever_it_stands() {
    // `s.name + 1` adds a number to a text: the operand fails with an invalid data type
    let invalid = "|stream InvalidDataType: The SQL expression contains an invalid data type.";
    let missing = "|stream InternalError: column nothing not found";
    let table: Table = &[
        ("select s.id from s3object s where s.id = (s.name + 1)", invalid),
        ("select s.id from s3object s where s.id between (s.name + 1) and 5", invalid),
        ("select s.id from s3object s where s.id between 1 and (s.name + 1)", invalid),
        ("select s.id from s3object s where s.name like (s.name + 1)", invalid),
        ("select s.id from s3object s where s.name like 'a%' escape (s.name + 1)", invalid),
        ("select (1, s.name + 1) from s3object s", invalid),
        ("select s.id from s3object s where s.id in (1, s.name + 1)", invalid),
        ("select s.id from s3object s where 1 in s.nothing", missing),
        ("select 1 + (s.name + 1) from s3object s", invalid),
        ("select 2 * (s.name + 1) from s3object s", invalid),
        ("select date_add(day, 1, s.nothing) from s3object s", missing),
        ("select date_diff(day, '2020-01-01T', s.nothing) from s3object s", missing),
        ("select substring('abc' from s.nothing) from s3object s", missing),
        ("select substring('abc' from 1 for s.nothing) from s3object s", missing),
        ("select s.id from s3object s where (s.name, 1) = (1, 1)", "|stream InternalError: Could not convert []byte{0x61, 0x6c, 0x69, 0x63, 0x65} to a number"),
        ("select s.id from s3object s where (s.name, 1) != (1, 1)", "|stream InternalError: Could not convert []byte{0x61, 0x6c, 0x69, 0x63, 0x65} to a number"),
        ("select date_add(year, 99999999999, '2020-01-01T00:00:00Z') from s3object s", "|stream InternalError: DATE_ADD() result is out of the range of timestamps"),
    ];
    check("failing operands", PEOPLE, CSV_USE, CSV_OUT, table).await;
}

#[tokio::test]
async fn a_path_of_the_from_clause_that_cannot_be_followed_fails_the_statement() {
    let table: Table = &[("select s.k from s3object[*].v.w s", "|stream InternalError: Cannot look up key in non-object value")];
    check("from path", "{\"v\":1}\n", JSON_LINES, CSV_OUT, table).await;
}

/// The output delimiter that is empty is a panic of the reference server at the first record that is
/// written.
const RUNTIME_FAULT_OUT: &str = "<CSV><FieldDelimiter></FieldDelimiter></CSV>";
const RUNTIME_FAULT: &str = "runtime error: index out of range [0] with length 0";

#[tokio::test]
async fn a_runtime_fault_ends_the_evaluation_wherever_the_records_are_sent() {
    let rows: String = (0..250).map(|row| format!("{row},x\n")).collect();
    let cases: [(&str, &str, &str); 3] = [
        // the queue of 100 records is full
        ("queue full", &rows, "select * from s3object"),
        // the limit is reached with records in the queue
        ("limit reached", &rows, "select * from s3object limit 5"),
        // the third row cannot be cast: the records before it are sent first
        ("pending error", "1\n2\nx\n", "select cast(_1 as int) from s3object"),
    ];
    for (label, object, sql) in cases {
        let outcome = run(object.as_bytes(), &request(sql, CSV_NONE, RUNTIME_FAULT_OUT)).await;
        assert_eq!(outcome.runtime_fault.as_deref(), Some(RUNTIME_FAULT), "{label}: {outcome:?}");
        assert!(outcome.records.is_empty(), "{label}: {outcome:?}");
    }
}

#[tokio::test]
async fn an_object_that_cannot_be_read_in_a_scan_range_ends_the_stream_with_an_error() {
    let object: String = (0..100).map(|row| format!("{row},x\n")).collect();
    let ranged = request("select * from s3object", CSV_NONE, CSV_OUT).replace("</SelectObjectContentRequest>", "<ScanRange><Start>0</Start><End>500</End></ScanRange></SelectObjectContentRequest>");
    let outcome = run_failing(object.as_bytes(), 10, &ranged).await;
    assert!(outcome.stream_error.is_some(), "{outcome:?}");
}

#[tokio::test]
async fn requests_that_are_cut_short_or_cannot_be_read_are_refused() {
    // the document ends inside of the name of a reference
    let outcome = run(b"", "<SelectObjectContentRequest><Expression>select &lt").await;
    assert_eq!(outcome.request_error.map(|(code, _)| code), Some("MalformedXML".to_string()));
    // the element of a format that has no options holds an element that is not closed
    let outcome = run(b"a\n", &request("select * from s3object", "<Parquet><Option></Parquet>", CSV_OUT)).await;
    assert_eq!(outcome.request_error.map(|(code, _)| code), Some("MalformedXML".to_string()));
    // the body of the request cannot be read
    struct Unreadable;
    impl std::io::Read for Unreadable {
        fn read(&mut self, _buffer: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("the body broke"))
        }
    }
    let error = s3lite_s3select::internal::s3select::new_s3_select(&mut Unreadable).err().expect("the request is refused");
    assert_eq!(error.to_string(), "the body broke");
}
