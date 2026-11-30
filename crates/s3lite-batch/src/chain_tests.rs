//! The step helper that carries an error through the steps that cannot fail.
#![warn(unused_must_use)]
use super::*;

#[tokio::test]
async fn a_step_runs_only_when_the_step_before_it_succeeded() {
    let value = continue_with(Ok(3u8), |value| async move { Ok(value + 1) }).await.unwrap();
    assert_eq!(value, 4);

    let error = continue_with(Err::<u8, anyhow::Error>(anyhow::anyhow!("the drive went away")), |_value| async move { Ok(0u8) }).await.unwrap_err();
    assert_eq!(error.to_string(), "the drive went away", "the failure is passed on, the next step never runs");
}