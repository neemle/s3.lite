use super::*;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, request_with_notifier,
};
use futures::StreamExt as _;
use s3lite_services::internal::ioutil::IoCloser;
use std::io::Cursor;

struct Csv(Cursor<&'static [u8]>);

impl std::io::Read for Csv {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        std::io::Read::read(&mut self.0, buf)
    }
}

impl IoCloser for Csv {
    fn close(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
}

async fn run_select(xml: &[u8]) -> (SelectObjectContentEventStream, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    const CSV: &[u8] = b"status\narchived\n";
    let (request, objects, _, notifier) = request_with_notifier(
        "SelectObjectContent", ("records", "archive.csv"), http::Method::POST, "/records/archive.csv?select&select-type=2",
        http::HeaderMap::new(), (), ScriptedObjects::default(), ScriptPolicy::default(), ScriptMetadata::default(),
        ScriptNotifier::default(),
    );
    let prepared = crate::ctx::Prepared::of(&request.extensions);
    let state = prepared.state;
    let lock = objects.locker.clone();
    let lock_ctx = lock.get_r_lock(&prepared.ctx, &state.infra.operation_timeout).await.unwrap();
    let held = Held { lock, lock_ctx };
    let source = new_object_read_seek_closer(
        Box::new(|offset| Ok(Box::new(Csv(Cursor::new(&CSV[offset as usize..]))))),
        CSV.len() as i64,
    );
    let engine = new_s3_select(&mut &*xml).unwrap().open(Box::new(source)).unwrap();
    let args = s3lite_services::cmd::EventArgs {
        event_name: event::OBJECT_ACCESSED_GET,
        bucket_name: "records".into(),
        object: ObjectInfo { name: "archive.csv".into(), ..Default::default() },
        ..Default::default()
    };

    (evaluate(state, engine, held, args), objects, notifier)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_select_evaluation_error_does_not_announce_a_completed_access() {
    const XML: &[u8] = b"<SelectObjectContentRequest>\
        <Expression>SELECT CAST(s.status AS INT) FROM S3Object s</Expression><ExpressionType>SQL</ExpressionType>\
        <InputSerialization><CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV></InputSerialization>\
        <OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>";
    let (stream, objects, notifier) = run_select(XML).await;

    let events = stream.collect::<Vec<_>>().await;

    let [Err(error)] = events.as_slice() else { panic!("expected only a terminal evaluation error, got {events:?}") };
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert_eq!(*objects.locker.calls.lock(), ["get_r_lock", "r_unlock"]);
    assert!(notifier.calls.lock().is_empty(), "a failed SELECT must not emit an access event");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_csv_formatter_closes_the_select_stream_after_its_error() {
    const XML: &[u8] = b"<SelectObjectContentRequest>\
        <Expression>SELECT * FROM S3Object</Expression><ExpressionType>SQL</ExpressionType>\
        <InputSerialization><CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV></InputSerialization>\
        <OutputSerialization><CSV><FieldDelimiter/></CSV></OutputSerialization></SelectObjectContentRequest>";
    let (mut stream, objects, notifier) = run_select(XML).await;
    let timeout = std::time::Duration::from_secs(3);
    let error = tokio::time::timeout(timeout, stream.next()).await.unwrap().unwrap().unwrap_err();
    assert_eq!(error.code(), &S3ErrorCode::InternalError);

    let next = tokio::time::timeout(timeout, stream.next()).await;

    assert!(matches!(next, Ok(None)), "a terminal format error must close the response stream, got {next:?}");
    assert_eq!(*objects.locker.calls.lock(), ["get_r_lock", "r_unlock"]);
    assert!(notifier.calls.lock().is_empty());
}
