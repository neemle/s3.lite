//! One call over many targets: the outputs and the errors keep the place of their target.
use s3lite_kernel::fan_out::{fan_out_all, fan_out_to};
use anyhow::anyhow;

fn offline() -> anyhow::Error {
    anyhow!("offline")
}

async fn tenfold_but_two(target: u32) -> anyhow::Result<u32> {
    if target == 2 {
        return Err(anyhow!("two failed"));
    }
    Ok(target * 10)
}

#[tokio::test]
async fn every_target_is_called_and_its_output_and_error_stay_at_its_place() {
    let (outputs, errors) = fan_out_all(&[1_u32, 2, 3], 0, |target| tenfold_but_two(*target)).await;
    assert_eq!(outputs, vec![10, 0, 30], "a failed call leaves the default output");
    assert!(errors[0].is_none() && errors[2].is_none());
    assert_eq!(errors[1].as_ref().unwrap().to_string(), "two failed");
}

#[tokio::test]
async fn an_absent_target_is_offline_and_a_cap_on_the_calls_changes_nothing_in_the_result() {
    let targets = [Some(1_u32), None, Some(3)];
    let (outputs, errors) = fan_out_to(&targets, offline, 1, |target| async move { Ok(target + 1) }).await;
    assert_eq!(outputs, vec![2, 0, 4]);
    assert_eq!(errors[1].as_ref().unwrap().to_string(), "offline");
    assert!(errors[0].is_none() && errors[2].is_none());
}
