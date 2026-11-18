use super::rate::new_limiter;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn a_request_above_the_burst_is_refused() {
    let limiter = new_limiter(100.0, 10);
    let error = limiter.wait_n(&CancellationToken::new(), 11).await.unwrap_err();
    assert_eq!(error.to_string(), "rate: Wait(n=11) exceeds limiter's burst 10");
}

#[tokio::test]
async fn a_limiter_without_a_rate_never_grants_tokens_but_a_zero_request_is_free() {
    let limiter = new_limiter(0.0, 10);
    let error = limiter.wait_n(&CancellationToken::new(), 1).await.unwrap_err();
    assert_eq!(error.to_string(), "rate: Wait(n=1) would exceed context deadline");
    limiter.wait_n(&CancellationToken::new(), 0).await.unwrap();
}

#[tokio::test]
async fn waiting_for_tokens_takes_the_time_they_need() {
    let limiter = new_limiter(1000.0, 100);
    let start = std::time::Instant::now();
    limiter.wait_n(&CancellationToken::new(), 100).await.unwrap();
    limiter.wait_n(&CancellationToken::new(), 100).await.unwrap();
    assert!(start.elapsed() >= std::time::Duration::from_millis(80), "the second hundred tokens need a tenth of a second");
}

#[tokio::test]
async fn a_canceled_wait_gives_its_tokens_back() {
    let limiter = std::sync::Arc::new(new_limiter(1.0, 10));
    limiter.wait_n(&CancellationToken::new(), 10).await.unwrap();
    let ctx = CancellationToken::new();
    let waiter = {
        let (limiter, ctx) = (limiter.clone(), ctx.clone());
        tokio::spawn(async move { limiter.wait_n(&ctx, 5).await })
    };
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    ctx.cancel();
    assert_eq!(waiter.await.unwrap().unwrap_err().to_string(), "context canceled");
    assert!(limiter.tokens() >= 0.0, "the reservation is undone");
}
