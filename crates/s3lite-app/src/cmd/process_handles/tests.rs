use super::*;
use anyhow::anyhow;

fn restarted() -> anyhow::Result<()> {
    Ok(())
}

fn not_restarted() -> anyhow::Result<()> {
    Err(anyhow!("exec failed"))
}

#[test]
fn clones_share_the_slots_and_new_handles_start_empty() {
    let handles = RootHandles::new(restarted);
    let clone = handles.clone();
    assert!(handles.logger_output().is_none());

    clone.set_logger_output(Arc::new(OsStderr));
    assert!(handles.logger_output().is_some());

    assert!(RootHandles::new(restarted).logger_output().is_none(), "two runs do not share handles");
}

#[test]
fn the_restart_of_the_handles_is_the_function_they_were_made_with() {
    assert!(RootHandles::new(restarted).restart().is_ok());
    assert_eq!(RootHandles::new(not_restarted).restart().unwrap_err().to_string(), "exec failed");
}
