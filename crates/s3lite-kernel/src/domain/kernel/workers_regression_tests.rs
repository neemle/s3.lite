use super::new;
use tokio::sync::Semaphore;

#[test]
fn an_oversized_batch_worker_setting_returns_an_error() {
    let setting = (Semaphore::MAX_PERMITS + 1).to_string();
    let count = setting.parse::<usize>().unwrap();
    let error = new(count).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!("n must be <= {}", Semaphore::MAX_PERMITS),
    );
    assert_eq!(new(8_usize).unwrap().size(), 8);
}
