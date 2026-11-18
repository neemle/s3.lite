//! PORT OF go-src/internal/store/store.go (189 lines)
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use super::*;
use crate::prelude::*;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

// xioutil "internal/ioutil"

pub const RETRY_INTERVAL: Duration = Duration::from_secs(3);

// type logger = func(ctx context.Context, err error, id string, errKind ...any)
pub type Logger = crate::internal::logger::LogOnce;

// Target - store target interface
pub trait StoreTarget: Send + Sync {
    fn name(&self) -> String;
    fn send_from_store(&self, key: Key) -> Result<()>;
}

pub use StoreTarget as Target;

// Store - Used to persist items.
pub trait Store<I>: Send + Sync {
    fn put(&self, item: I) -> Result<Key>;
    fn put_multiple(&self, item: Vec<I>) -> Result<Key>;
    fn get_value(&self, key: &Key) -> Result<I>;
    fn get_multiple(&self, key: &Key) -> Result<Vec<I>>;
    fn get_raw(&self, key: &Key) -> Result<Vec<u8>>;
    fn put_raw(&self, bytes: Vec<u8>) -> Result<Key>;
    fn length(&self) -> i32;
    fn list_all(&self) -> Vec<Key>;
    fn delete_key(&self, key: &Key) -> Result<()>;
    fn open(&self) -> Result<()>;
    fn delete(&self) -> Result<()>;
}

// Key denotes the key present in the store.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Key {
    pub name: String,
    pub compress: bool,
    pub extension: String,
    pub item_count: i32,
}

impl Key {
    // String returns the filepath name
    pub fn string(&self) -> String {
        let mut key_str = self.name.clone();
        if self.item_count > 1 {
            key_str = format!("{}:{}", self.item_count, self.name);
        }
        key_str
            + &self.extension
            + &(|| -> String {
                if self.compress {
                    return COMPRESS_EXT.to_string();
                }
                String::new()
            })()
    }
}

pub fn get_item_count(key: &str) -> (i32, Option<Error>) {
    let count = 1;
    let parts: Vec<&str> = key.split(':').collect();
    if parts.len() == 2 {
        return match parts[0].parse::<i32>() {
            Ok(n) => (n, None),
            Err(error) => (0, Some(anyhow!(error))),
        };
    }
    (count, None)
}

pub fn parse_key(k: &str) -> Key {
    let mut key = Key::default();
    key.name = k.to_string();
    if k.ends_with(COMPRESS_EXT) {
        key.compress = true;
        key.name = key.name.strip_suffix(COMPRESS_EXT).unwrap_or(&key.name).to_string();
    }
    key.item_count = get_item_count(k).0;
    if key.item_count > 1 {
        let prefix = format!("{}:", key.item_count);
        key.name = key.name.strip_prefix(prefix.as_str()).unwrap_or(&key.name).to_string();
    }
    let values: Vec<&str> = key.name.split('.').collect();
    if values.len() == 2 {
        key.extension = format!(".{}", values[1]);
        key.name = key.name.strip_suffix(key.extension.as_str()).unwrap_or(&key.name).to_string();
    }
    key
}

// replayItems - Reads the items from the store and replays.
pub fn replay_items<I: Send + Sync + 'static>(
    store: Arc<dyn Store<I>>,
    done_ch: CancellationToken,
    _log: Logger,
    _id: String,
) -> mpsc::Receiver<Key> {
    let (key_ch, receiver) = mpsc::channel::<Key>(1);

    tokio::spawn(async move {
        // defer xioutil.SafeClose(keyCh): keyCh sender dropped on return

        let mut retry_ticker = tokio::time::interval_at(tokio::time::Instant::now() + RETRY_INTERVAL, RETRY_INTERVAL);

        loop {
            for key in store.list_all() {
                tokio::select! {
                    _ = key_ch.send(key) => {
                        // Get next key.
                    }
                    _ = done_ch.cancelled() => {
                        return;
                    }
                }
            }

            tokio::select! {
                _ = retry_ticker.tick() => {}
                _ = done_ch.cancelled() => {
                    return;
                }
            }
        }
    });

    receiver
}

// sendKey - send := func(key Key) bool of sendItems: replays one key until it succeeds; false when done.
async fn send_key(target: &Arc<dyn Target>, key: Key, done_ch: &CancellationToken, logger: &Logger, retry_ticker: &mut tokio::time::Interval) -> bool {
    loop {
        let error = target.send_from_store(key.clone());
        let error = match error {
            Ok(()) => break,
            Err(send_error) => send_error,
        };

        logger(
            &Ctx::background(),
            Some(&anyhow!("unable to send log entry to '{}' err '{}'", target.name(), error)),
            &target.name(),
            &[],
        );

        tokio::select! {
            // Retrying after 3secs back-off
            _ = retry_ticker.tick() => {}
            _ = done_ch.cancelled() => {
                return false;
            }
        }
    }
    true
}

// sendItems - Reads items from the store and re-plays.
pub async fn send_items(target: Arc<dyn Target>, mut key_ch: mpsc::Receiver<Key>, done_ch: CancellationToken, logger: Logger) {
    let mut retry_ticker = tokio::time::interval_at(tokio::time::Instant::now() + RETRY_INTERVAL, RETRY_INTERVAL);

    loop {
        tokio::select! {
            key = key_ch.recv() => {
                let Some(key) = key else { return };

                if !send_key(&target, key, &done_ch, &logger, &mut retry_ticker).await {
                    return;
                }
            }
            _ = done_ch.cancelled() => {
                return;
            }
        }
    }
}

// StreamItems reads the keys from the store and replays the corresponding item to the target.
pub fn stream_items<I: Send + Sync + 'static>(
    store: Arc<dyn Store<I>>,
    target: Arc<dyn Target>,
    done_ch: CancellationToken,
    logger: Logger,
) {
    tokio::spawn(async move {
        let key_ch = replay_items(store, done_ch.clone(), logger.clone(), target.name());
        send_items(target, key_ch, done_ch, logger).await;
    });
}

// Failures of a log target store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum StoreError {
    /// ErrNotConnected - indicates that the target connection is not active.
    /// (errors.New("not connected to target server/service"))
    #[error("not connected to target server/service")]
    NotConnected,
}
