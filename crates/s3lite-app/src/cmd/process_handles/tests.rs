use super::*;

#[test]
fn clones_share_the_slots_and_new_handles_start_empty() {
    let handles = RootHandles::default();
    let clone = handles.clone();
    assert!(handles.logger_output().is_none());

    clone.set_logger_output(Some(Arc::new(OsStderr)));
    assert!(handles.logger_output().is_some());

    assert!(RootHandles::default().logger_output().is_none(), "two runs do not share handles");
}
