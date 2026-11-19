//! The CSV reader as S3 Select configures it: lazy quotes, any number of fields per record, no trimming; comment lines,
//! empty lines, custom delimiters, quote and escape characters, the line endings and the errors of the source.
use super::{is_eof, new_reader, Reader};
use std::io::{Cursor, Read};

fn reader(input: &[u8]) -> Reader {
    new_reader(Box::new(Cursor::new(input.to_vec())))
}

/// All records up to the end of the input; the error that ends the reading is returned with them.
fn records(mut reader: Reader) -> (Vec<Vec<String>>, anyhow::Error) {
    let mut out = Vec::new();
    loop {
        match reader.read_into() {
            Ok(record) => out.push(record),
            Err(error) => return (out, error),
        }
    }
}

fn rows(reader: Reader) -> Vec<Vec<String>> {
    let (rows, error) = records(reader);
    assert!(is_eof(&error), "the input ends with the end of file, not with {error}");
    rows
}

fn row(fields: &[&str]) -> Vec<String> {
    fields.iter().map(ToString::to_string).collect()
}

#[test]
fn records_are_split_at_the_delimiter_and_empty_lines_are_skipped() {
    assert_eq!(rows(reader(b"a,b\r\nc,d\n\r\n\ne,f")), vec![row(&["a", "b"]), row(&["c", "d"]), row(&["e", "f"])]);
    assert_eq!(rows(reader(b"")), Vec::<Vec<String>>::new());
    assert_eq!(rows(reader(b"a,b\r")), vec![row(&["a", "b"])]);
    assert_eq!(rows(reader(b"\r")), Vec::<Vec<String>>::new());
    assert_eq!(rows(reader(b"a,,b,\n,\n")), vec![row(&["a", "", "b", ""]), row(&["", ""])]);
}

#[test]
fn comment_lines_are_skipped() {
    let mut csv = reader(b"#x\na,b\n#y\nc\n");
    csv.comment = '#';
    assert_eq!(rows(csv), vec![row(&["a", "b"]), row(&["c"])]);
    // without a comment character the line is data
    assert_eq!(rows(reader(b"#x,1\n")), vec![row(&["#x", "1"])]);
}

#[test]
fn quoted_fields_hold_delimiters_lines_and_doubled_quotes() {
    assert_eq!(rows(reader(b"\"a,b\",c\n")), vec![row(&["a,b", "c"])]);
    assert_eq!(rows(reader(b"\"a\nb\",c\n")), vec![row(&["a\nb", "c"])]);
    assert_eq!(rows(reader(b"\"x\"\"y\",z\n")), vec![row(&["x\"y", "z"])]);
    assert_eq!(rows(reader(b"\"a\",\"b\"\n\"\",\"\"\n")), vec![row(&["a", "b"]), row(&["", ""])]);
}

#[test]
fn an_escape_character_other_than_the_quote_escapes_the_next_character() {
    let mut csv = reader(b"\"x\\\"y\",\"a\\bc\"\n");
    csv.quote_escape = '\\';
    assert_eq!(rows(csv), vec![row(&["x\"y", "abc"])]);
}

#[test]
fn quotes_in_the_wrong_place_are_data() {
    // a quote inside an unquoted field
    assert_eq!(rows(reader(b"a\"b,c\n")), vec![row(&["a\"b", "c"])]);
    // a quote that does not end its field: the field goes on to the next quote
    assert_eq!(rows(reader(b"\"ab\"c,d\n")), vec![row(&["ab\"c,d\n"])]);
    // a quoted field that is never closed
    assert_eq!(rows(reader(b"\"abc")), vec![row(&["abc"])]);
    assert_eq!(rows(reader(b"\"abc\ndef\n")), vec![row(&["abc\ndef\n"])]);
}

#[test]
fn quoting_can_be_switched_off() {
    let mut csv = reader(b"\"a\",b\n");
    csv.quote = None;
    assert_eq!(rows(csv), vec![row(&["\"a\"", "b"])]);
}

#[test]
fn delimiters_may_be_any_character() {
    let mut csv = reader("a\u{e9}b\"x\u{e9}c\u{e9}\n".as_bytes());
    csv.comma = '\u{e9}';
    assert_eq!(rows(csv), vec![row(&["a", "b\"x", "c", ""])]);
    let mut csv = reader("\u{ab}x\u{e9}y\u{ab},z\n".as_bytes());
    csv.quote = Some('\u{ab}');
    csv.quote_escape = '\u{ab}';
    csv.comma = ',';
    assert_eq!(rows(csv), vec![row(&["x\u{e9}y", "z"])]);
}

#[test]
fn invalid_utf8_becomes_the_replacement_character() {
    let mut csv = reader(b"a\xffb,\xe2\x82\n\xc3\x28,\xf0\x9f\x98\x80,\x80\n");
    csv.comma = ',';
    assert_eq!(
        rows(csv),
        vec![row(&["a\u{fffd}b", "\u{fffd}"]), row(&["\u{fffd}(", "\u{1f600}", "\u{fffd}"])]
    );
    // an invalid sequence next to the delimiter does not hide it
    let mut csv = reader(b"a\xe2\xe2,b\n");
    csv.comma = ',';
    assert_eq!(rows(csv), vec![row(&["a\u{fffd}\u{fffd}", "b"])]);
}

#[test]
fn delimiters_that_cannot_be_told_apart_are_rejected() {
    let message = "csv: invalid field or comment delimiter";
    for (comma, comment) in [('"', '\0'), ('\n', '\0'), ('\r', '\0'), ('\0', '\0'), ('\u{fffd}', '\0'), (',', ','), (',', '\n'), (',', '"')] {
        let mut csv = reader(b"a,b\n");
        csv.comma = comma;
        csv.comment = comment;
        assert_eq!(csv.read_into().unwrap_err().to_string(), message, "{comma:?} {comment:?}");
    }
}

/// A source that gives its text and then fails.
struct Failing {
    text: Cursor<Vec<u8>>,
}

impl Read for Failing {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match self.text.read(buffer)? {
            0 => Err(std::io::Error::other("the source broke")),
            count => Ok(count),
        }
    }
}

fn failing(text: &[u8]) -> Reader {
    new_reader(Box::new(Failing { text: Cursor::new(text.to_vec()) }))
}

#[test]
fn an_error_of_the_source_ends_the_reading() {
    let (rows, error) = records(failing(b"a,b\n"));
    assert_eq!(rows, vec![row(&["a", "b"])]);
    assert_eq!(error.to_string(), "the source broke");
    // the record that was cut by the error is reported with the error, not as data
    let (rows, error) = records(failing(b"a,b\nc,d"));
    assert_eq!(rows, vec![row(&["a", "b"])]);
    assert_eq!(error.to_string(), "the source broke");
    // inside a quoted field
    let (rows, error) = records(failing(b"\"abc\n"));
    assert!(rows.is_empty());
    assert_eq!(error.to_string(), "the source broke");
}

#[test]
fn delimiters_that_cannot_delimit_are_an_error() {
    for bad in ['\0', '"', '\r', '\n', '\u{fffd}'] {
        let mut r = reader(b"a,b\n");
        r.comma = bad;
        assert_eq!(r.read_into().unwrap_err().to_string(), "csv: invalid field or comment delimiter", "{bad:?}");
    }
    let mut r = reader(b"a,b\n");
    r.comment = ',';
    assert_eq!(r.read_into().unwrap_err().to_string(), "csv: invalid field or comment delimiter");
    let mut r = reader(b"a,b\n");
    r.comment = '"';
    assert_eq!(r.read_into().unwrap_err().to_string(), "csv: invalid field or comment delimiter");
}

#[test]
fn a_carriage_return_inside_of_a_line_stays_and_one_at_the_end_of_the_input_goes() {
    assert_eq!(rows(reader(b"a\rb,c\nd\r")), vec![row(&["a\rb", "c"]), row(&["d"])]);
    assert_eq!(rows(reader(b"a\rb")), vec![row(&["a\rb"])]);
}
