use super::*;

#[tokio::test]
async fn a_pipeline_without_a_consumer_finishes_by_closing_what_it_holds() {
    let (results, _received) = tokio::sync::mpsc::channel(1);
    let mut pipeline = ResyncResults { ch: Some(results), wg: None };
    let (worker, _tasks) = tokio::sync::mpsc::channel(1);
    let mut workers = vec![Some(worker)];
    let mut handles = vec![tokio::spawn(async {})];
    pipeline.finish(&mut workers, &mut handles).await;
    assert!(workers[0].is_none() && handles.is_empty() && pipeline.ch.is_none() && pipeline.wg.is_none());
}
