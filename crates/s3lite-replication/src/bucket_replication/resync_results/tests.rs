use super::*;
use std::sync::{atomic::{AtomicUsize, Ordering}, Arc};

#[tokio::test]
async fn finish_stops_the_workers_first_so_the_consumer_applies_every_outcome_it_ever_sent() {
    let applied = Arc::new(AtomicUsize::new(0));
    let (results_tx, mut results_rx) = tokio::sync::mpsc::channel::<TargetReplicationResyncStatus>(4);
    let counter = applied.clone();
    let consumer = tokio::spawn(async move {
        while results_rx.recv().await.is_some() {
            counter.fetch_add(1, Ordering::SeqCst);
        }
    });

    let (worker_tx, mut worker_rx) = tokio::sync::mpsc::channel::<ReplicateObjectInfo>(4);
    let results_of_worker = results_tx.clone();
    let producer = tokio::spawn(async move {
        while worker_rx.recv().await.is_some() {
            let _ = results_of_worker.try_send(TargetReplicationResyncStatus::default());
        }
    });

    let mut results = ResyncResults { ch: Some(results_tx), wg: Some(consumer) };
    let mut workers = vec![Some(worker_tx)];
    let mut worker_wg = vec![producer];
    workers[0].as_ref().unwrap().send(ReplicateObjectInfo::default()).await.unwrap();
    workers[0].as_ref().unwrap().send(ReplicateObjectInfo::default()).await.unwrap();

    results.finish(&mut workers, &mut worker_wg).await;
    assert!(workers[0].is_none(), "the input channel of the worker is closed");
    assert!(worker_wg.is_empty(), "the producer workers are waited for");
    assert!(results.ch.is_none(), "only then the result channel is closed");
    assert_eq!(applied.load(Ordering::SeqCst), 2, "the consumer applied both outcomes before finish returned");

    results.finish(&mut workers, &mut worker_wg).await;
    assert!(results.wg.is_none(), "a second finish has nothing left to wait for");
}