use super::errgroup::{AsyncClosureMarker, ClosureMarker, Group, with_n_errs};

#[tokio::test]
async fn group_wait_keeps_results_in_task_order_across_the_supported_callback_shapes() {
    let group = with_n_errs(5).with_concurrency(2);

    for (index, fail) in [(0, false), (2, true)] {
        group.spawn::<ClosureMarker, _>(
            move || {
                assert!(!fail, "blocking metadata reader");
                Ok(())
            },
            index,
        );
    }
    group.spawn::<AsyncClosureMarker, _>(|| async { Err(anyhow::anyhow!("quota lookup unavailable")) }, 1);
    group.spawn(async { panic!("scheduled status refresh") }, 3);
    group.spawn(async { Ok(()) }, 4);

    let errors = group.wait().await;
    assert_eq!(errors.len(), 5);
    assert!(errors[0].is_none());
    assert_eq!(errors[1].as_ref().unwrap().to_string(), "quota lookup unavailable");
    assert!(errors[2].as_ref().unwrap().to_string().contains("blocking metadata reader"));
    assert_eq!(errors[3].as_ref().unwrap().to_string(), "errgroup: task panicked");
    assert!(errors[4].is_none());
    assert!(group.wait().await.iter().all(Option::is_none));
}

#[tokio::test]
async fn a_default_group_waits_for_completion_without_allocating_error_slots() {
    let group = Group::default().with_concurrency(0);
    let (send, done) = tokio::sync::oneshot::channel();
    group.spawn(async { Err(anyhow::anyhow!("a task without a reporting slot failed")) }, 1);
    group.spawn(async move {
        send.send(12).unwrap();
        Ok(())
    }, 0);
    assert!(group.wait().await.is_empty());
    assert_eq!(done.await.unwrap(), 12);
}
