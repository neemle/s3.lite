use super::*;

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
