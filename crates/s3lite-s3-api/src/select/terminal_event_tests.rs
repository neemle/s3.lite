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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_select_evaluation_error_does_not_announce_a_completed_access() {
    const CSV: &[u8] = b"status\narchived\n";
    const XML: &[u8] = b"<SelectObjectContentRequest>\
        <Expression>SELECT CAST(s.status AS INT) FROM S3Object s</Expression><ExpressionType>SQL</ExpressionType>\
        <InputSerialization><CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV></InputSerialization>\
        <OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>";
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
    let engine = new_s3_select(&mut &XML[..]).unwrap().open(Box::new(source)).unwrap();
    let args = s3lite_services::cmd::EventArgs {
        event_name: event::OBJECT_ACCESSED_GET,
        bucket_name: "records".into(),
        object: ObjectInfo { name: "archive.csv".into(), ..Default::default() },
        ..Default::default()
    };

    let events = evaluate(state, engine, held, args).collect::<Vec<_>>().await;

    let [Err(error)] = events.as_slice() else { panic!("expected only a terminal evaluation error, got {events:?}") };
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert_eq!(*objects.locker.calls.lock(), ["get_r_lock", "r_unlock"]);
    assert!(notifier.calls.lock().is_empty(), "a failed SELECT must not emit an access event");
}
