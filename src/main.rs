//! PORT OF go-src/main.go
fn main() {
    // Go: package inits (incl. `_ "internal/init"`) run before main.
    s3lite::bootstrap::init_all();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(std::cmp::max(4, std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4)))
        .enable_all()
        .build()
        .expect("tokio runtime");
    let args: Vec<String> = std::env::args().collect();
    // cmd::Main is a sync fn that may block_on internally; run it on a blocking thread of the runtime
    // so that Handle::current() is available to it.
    let _guard = rt.enter();
    rt.block_on(async move {
        tokio::task::spawn_blocking(move || s3lite::cmd::Main(args)).await.expect("s3lite::cmd::Main panicked");
    });
}
