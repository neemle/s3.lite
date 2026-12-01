use super::*;
use crate::DefaultMetacacheHost;

#[tokio::test(start_paused = true)]
async fn stopping_the_server_before_the_object_layer_is_ready_stops_the_saver() {
    let shutdown = Ctx::background();
    let manager = MetacacheManager::new(Arc::new(DefaultMetacacheHost));
    let signal = shutdown.clone();
    let task = tokio::spawn(async move { manager.run_saver(&signal).await });
    tokio::task::yield_now().await;
    shutdown.cancel();

    tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .expect("the saver should stop while it waits for the object layer")
        .unwrap();
}
