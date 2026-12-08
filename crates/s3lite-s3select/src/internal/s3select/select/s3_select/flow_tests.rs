use std::collections::VecDeque;
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use parking_lot::Mutex;

use super::{BytesBuffer, EvalQueue, OutputFormat, RecordReader, S3Select, new_message_writer};
use crate::internal::ResponseSink;
use crate::internal::s3select::{csv, json, sql};
use crate::prelude::Result;

struct Rows {
    next: VecDeque<Result<Box<dyn sql::Record>>>,
    reads: Arc<AtomicUsize>,
}

impl RecordReader for Rows {
    fn read_into(&mut self) -> Result<Box<dyn sql::Record>> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.next
            .pop_front()
            .unwrap_or_else(|| Err(s3lite_errkit::StreamEnd.into()))
    }

    fn close(&mut self) -> Result<()> {
        Ok(())
    }
}

fn row(amount: i64) -> Result<Box<dyn sql::Record>> {
    let record: Box<dyn sql::Record> = Box::new(json::new_record(sql::SELECT_FMT_JSON));
    Ok(record.set("amount", sql::from_int(amount)))
}

fn selector(
    query: &str,
    items: impl IntoIterator<Item = Result<Box<dyn sql::Record>>>,
) -> (S3Select, Arc<AtomicUsize>) {
    let reads = Arc::new(AtomicUsize::new(0));
    let adapter = Rows {
        next: items.into_iter().collect(),
        reads: reads.clone(),
    };
    let select = S3Select {
        statement: Mutex::new(sql::parse_select_statement(query).unwrap()),
        output: OutputFormat::Csv(csv::WriterArgs::default()),
        progress_enabled: false,
        progress_reader: None,
        record_reader: Mutex::new(Box::new(adapter)),
    };
    (select, reads)
}

struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn pieces(wire: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut rest = wire;
    let mut frames = Vec::new();
    while !rest.is_empty() {
        let size = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        let headers = u32::from_be_bytes(rest[4..8].try_into().unwrap()) as usize;
        let payload_start = 12 + headers;
        frames.push((&rest[12..payload_start], &rest[payload_start..size - 4]));
        rest = &rest[size..];
    }
    frames
}

fn names_header(header: &[u8], name: &[u8]) -> bool {
    header.windows(name.len()).any(|bytes| bytes == name)
}

async fn evaluate(select: &mut S3Select) -> Vec<u8> {
    let out = Arc::new(Mutex::new(Vec::new()));
    let sink: ResponseSink = Box::new(Captured(out.clone()));
    select.evaluate(Arc::new(Mutex::new(sink))).await.unwrap();
    let wire = out.lock().clone();
    wire
}

#[tokio::test]
async fn a_limit_counts_selected_rows_and_does_not_read_past_the_last_one() {
    let (mut select, reads) = selector(
        "select s.amount from s3object s where s.amount > 0 limit 2",
        [-1, 4, 8, 16].map(row),
    );
    let wire = evaluate(&mut select).await;
    let frames = pieces(&wire);
    assert_eq!(reads.load(Ordering::Relaxed), 3);
    assert!(names_header(frames[0].0, b"Records"));
    assert_eq!(frames[0].1, b"4\n8\n");
    assert!(names_header(frames[1].0, b"Stats"));
    assert!(names_header(frames[2].0, b"End"));
    select.close().unwrap();
}

#[tokio::test]
async fn clean_end_of_input_sends_one_aggregate_output_after_reading_every_row() {
    let (mut select, reads) = selector(
        "select count(*), min(s.amount), sum(s.amount) from s3object s",
        [-2, 4, 8].map(row),
    );
    let wire = evaluate(&mut select).await;
    let frames = pieces(&wire);
    assert_eq!(reads.load(Ordering::Relaxed), 4);
    assert_eq!(frames[0].1, b"3,-2,10\n");
    assert!(names_header(frames[2].0, b"End"));
}

#[tokio::test]
async fn a_source_error_flushes_the_records_it_already_read_and_sends_a_terminal_error() {
    let (mut select, reads) = selector(
        "select s.amount from s3object s",
        [
            row(9),
            Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "object stream disconnected").into()),
        ],
    );
    let wire = evaluate(&mut select).await;
    let frames = pieces(&wire);
    assert_eq!(reads.load(Ordering::Relaxed), 2);
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0].1, b"9\n");
    assert!(names_header(frames[1].0, b"InternalError"));
    assert!(names_header(frames[1].0, b"object stream disconnected"));
}

#[tokio::test]
async fn limit_zero_finishes_without_reading_an_input_row() {
    let (mut select, reads) = selector("select * from s3object limit 0", [row(23)]);
    let wire = evaluate(&mut select).await;
    let frames = pieces(&wire);
    assert_eq!(reads.load(Ordering::Relaxed), 0);
    assert_eq!(frames.len(), 2);
    assert!(names_header(frames[0].0, b"Stats"));
    assert!(names_header(frames[1].0, b"End"));
}

#[tokio::test]
async fn output_keeps_row_order_when_the_evaluator_reuses_its_full_queue() {
    let query = "select s.amount as number from s3object s";
    let (mut select, reads) = selector(query, (1..=103).map(row));
    let wire = evaluate(&mut select).await;
    let values = pieces(&wire)
        .into_iter()
        .filter(|(header, _)| names_header(header, b"Records"))
        .flat_map(|(_, part)| part.iter().copied())
        .collect::<Vec<_>>();
    let expected: String = (1..=103).map(|number| format!("{number}\n")).collect();
    assert_eq!(values, expected.as_bytes());
    assert_eq!(reads.load(Ordering::Relaxed), 104);
}

#[tokio::test]
async fn where_type_errors_stop_after_the_offending_row_and_keep_the_select_error_code() {
    let query = "select s.amount from s3object s where s.amount LIKE '4%'";
    let (mut select, reads) = selector(query, [row(4), row(8)]);
    let wire = evaluate(&mut select).await;
    let frames = pieces(&wire);
    assert_eq!(reads.load(Ordering::Relaxed), 1);
    assert_eq!(frames.len(), 1);
    assert!(names_header(frames[0].0, b"LikeInvalidInputs"));
}

#[tokio::test]
async fn oversized_output_record_reports_a_select_error_without_sending_partial_data() {
    let record: Box<dyn sql::Record> = Box::new(json::new_record(sql::SELECT_FMT_JSON));
    let record = record.set("amount", sql::from_string(&"x".repeat(1 << 20)));
    let (mut select, reads) = selector("select * from s3object", [Ok(record)]);
    let wire = evaluate(&mut select).await;
    let frames = pieces(&wire);
    assert_eq!(reads.load(Ordering::Relaxed), 2);
    assert_eq!(frames.len(), 1);
    assert!(names_header(frames[0].0, b"OverMaxRecordSize"));
}

#[test]
fn output_marshaling_honors_delimiters_and_preserves_original_csv_bytes() {
    let (mut select, _) = selector("select * from s3object", []);
    let record = row(9).unwrap();
    select.output = OutputFormat::Json(json::WriterArgs {
        record_delimiter: "|".into(),
    });
    let mut output = BytesBuffer::default();
    select.marshal(&mut output, record.as_ref()).unwrap();
    assert_eq!(output.bytes(), br#"{"amount":9}|"#);

    let record: Box<dyn sql::Record> = Box::new(csv::new_record());
    let field = crate::internal::s3select::rawbytes::bytes_to_string(b"raw\xff");
    let record = record.set("_1", sql::from_string(&field));
    select.output = OutputFormat::Csv(Default::default());
    output.reset();
    select.marshal(&mut output, record.as_ref()).unwrap();
    assert_eq!(output.bytes(), b"raw\xff\n");
}

#[tokio::test]
async fn a_bad_csv_output_delimiter_leaves_the_write_error_in_the_queue() {
    let (mut select, _) = selector("select * from s3object", []);
    select.output = OutputFormat::Csv(csv::WriterArgs {
        field_delimiter: Some('\n'),
        ..Default::default()
    });
    let sink: ResponseSink = Box::new(std::io::sink());
    let writer = new_message_writer(Arc::new(Mutex::new(sink)), None);
    let mut queue = EvalQueue::new(writer, 1);
    queue.push(row(9).unwrap());
    assert!(!queue.flush(&select).await.unwrap());
    let error = queue.err.unwrap();
    assert!(
        error.to_string().contains("invalid field or comment delimiter"),
        "{error:#}"
    );
}

#[tokio::test]
async fn a_legacy_empty_csv_delimiter_returns_the_typed_format_error() {
    let (mut select, _) = selector("select * from s3object", [row(9)]);
    select.output = OutputFormat::Csv(csv::WriterArgs {
        field_delimiter: None,
        ..Default::default()
    });
    let sink: ResponseSink = Box::new(std::io::sink());
    let error = select.evaluate(Arc::new(Mutex::new(sink))).await.unwrap_err();
    assert!(error.downcast_ref::<super::RuntimeFault>().is_some(), "{error:#}");
    assert!(error.to_string().contains("index out of range"));
}

#[tokio::test]
async fn format_errors_propagate_when_the_evaluator_flushes_a_limit_full_queue_or_pending_rows() {
    let inputs = [
        ("select * from s3object limit 1", vec![row(1)]),
        ("select * from s3object", (1..=100).map(row).collect()),
        (
            "select * from s3object",
            vec![row(1), Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe).into())],
        ),
    ];
    for (query, rows) in inputs {
        let (mut select, _) = selector(query, rows);
        select.output = OutputFormat::Csv(csv::WriterArgs {
            field_delimiter: None,
            ..Default::default()
        });
        let sink: ResponseSink = Box::new(std::io::sink());
        let error = select.evaluate(Arc::new(Mutex::new(sink))).await.unwrap_err();
        assert!(error.is::<super::RuntimeFault>(), "{query}: {error:#}");
    }
}

#[tokio::test]
async fn an_invalid_aggregate_input_finishes_with_an_error_before_more_reads() {
    let record: Box<dyn sql::Record> = Box::new(json::new_record(sql::SELECT_FMT_JSON));
    let record = record.set("amount", sql::from_string("unavailable"));
    let (mut select, reads) = selector("select sum(s.amount) from s3object s", [Ok(record), row(9)]);
    let wire = evaluate(&mut select).await;
    let frames = pieces(&wire);
    assert_eq!(reads.load(Ordering::Relaxed), 1);
    assert_eq!(frames.len(), 1);
    assert!(names_header(frames[0].0, b"InternalError"));
    assert!(names_header(frames[0].0, b"SUM() requires a numeric argument"));
}

#[tokio::test]
async fn json_projection_uses_the_json_output_record() {
    let (mut select, _) = selector("select s.amount as quantity from s3object s", [row(9)]);
    select.output = OutputFormat::Json(json::WriterArgs {
        record_delimiter: "|".into(),
    });
    let wire = evaluate(&mut select).await;
    assert_eq!(pieces(&wire)[0].1, br#"{"quantity":9}|"#);
}

fn oversized_row() -> Result<Box<dyn sql::Record>> {
    let record: Box<dyn sql::Record> = Box::new(json::new_record(sql::SELECT_FMT_JSON));
    Ok(record.set("amount", sql::from_string(&"x".repeat(1 << 20))))
}

#[tokio::test]
async fn a_rejected_full_queue_or_last_limited_row_stops_the_reader() {
    let inputs = [
        ("select * from s3object limit 1", vec![oversized_row(), row(0)], 1),
        (
            "select * from s3object",
            (1..100).map(row).chain([oversized_row(), row(0)]).collect(),
            100,
        ),
    ];
    for (query, rows, expected_reads) in inputs {
        let (mut select, reads) = selector(query, rows);
        let wire = evaluate(&mut select).await;
        let frames = pieces(&wire);
        assert_eq!(reads.load(Ordering::Relaxed), expected_reads);
        assert_eq!(frames.len(), 1);
        assert!(names_header(frames[0].0, b"OverMaxRecordSize"));
    }
}

#[tokio::test]
async fn oversized_queued_data_takes_precedence_over_a_later_read_error() {
    let (mut select, _) = selector(
        "select * from s3object",
        [
            oversized_row(),
            Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "read stopped").into()),
        ],
    );
    let wire = evaluate(&mut select).await;
    let frames = pieces(&wire);
    assert_eq!(frames.len(), 1);
    assert!(names_header(frames[0].0, b"OverMaxRecordSize"));
}

struct Disconnected;

impl Write for Disconnected {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn a_disconnected_response_cannot_receive_queued_records_or_terminal_frames() {
    let (select, _) = selector("select * from s3object", []);
    let sink: ResponseSink = Box::new(Disconnected);
    let writer = new_message_writer(Arc::new(Mutex::new(sink)), None);
    let mut queue = EvalQueue::new(writer.clone(), 1);
    queue.push(row(9).unwrap());
    assert!(queue.flush(&select).await.unwrap());
    writer.finish(0, 0).await.unwrap();
    assert_eq!(writer.bytes_returned.load(Ordering::SeqCst), 0);
    queue.push(row(10).unwrap());
    assert!(!queue.flush(&select).await.unwrap());
    assert!(queue.err.is_none());
}

#[tokio::test]
async fn a_from_path_on_a_csv_record_sends_a_data_source_error() {
    let record: Box<dyn sql::Record> = Box::new(csv::new_record());
    let (mut select, reads) = selector("select * from s3object[*].items", [Ok(record), row(8)]);
    let wire = evaluate(&mut select).await;
    let frames = pieces(&wire);
    assert_eq!(reads.load(Ordering::Relaxed), 1);
    assert_eq!(frames.len(), 1);
    assert!(names_header(frames[0].0, b"DataSource"));
}

#[tokio::test]
async fn an_error_computing_the_final_aggregate_is_returned_to_the_client() {
    let (mut select, reads) = selector("select sum(s.amount) / 0 from s3object s", [row(11)]);
    let wire = evaluate(&mut select).await;
    let frames = pieces(&wire);
    assert_eq!(reads.load(Ordering::Relaxed), 2);
    assert_eq!(frames.len(), 1);
    assert!(names_header(frames[0].0, b"cannot divide by 0"));
}
