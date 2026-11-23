//! PORT OF go-src/internal/store/store.go (189 lines)
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use crate::internal::store::store;
use crate::internal::store::queuestore::COMPRESS_EXT;
use crate::prelude::Result;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use crate::internal::logger::ReqInfoPtr as _;
use crate::internal::store::store::Store as _;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

// xioutil "internal/ioutil"

pub(crate) const RETRY_INTERVAL: Duration = Duration::from_secs(3);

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
    fn length(&self) -> i32;
    fn list_all(&self) -> Vec<Key>;
    fn delete_key(&self, key: &Key) -> Result<()>;
    fn open(&self) -> Result<()>;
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
        let name = if self.item_count > 1 { format!("{}:{}", self.item_count, self.name) } else { self.name.clone() };
        name + &self.extension + if self.compress { COMPRESS_EXT } else { "" }
    }
}

// The number of items of an entry: `<count>:<name>` entries hold that many (0 when the count is no number), any other one item.
fn item_count(key: &str) -> i32 {
    match key.split(':').collect::<Vec<&str>>().as_slice() {
        [count, _] => count.parse::<i32>().unwrap_or(0),
        _ => 1,
    }
}

// The key of a stored file name: `[<count>:]<name>[.<extension>][.snappy]`.
pub fn parse_key(file_name: &str) -> Key {
    let (rest, compress) = match file_name.strip_suffix(COMPRESS_EXT) {
        Some(rest) => (rest, true),
        None => (file_name, false),
    };
    let item_count = item_count(file_name);
    let rest = if item_count > 1 { rest.strip_prefix(&format!("{item_count}:")).unwrap_or(rest) } else { rest };
    let (name, extension) = match rest.split_once('.') {
        Some((name, extension)) if !extension.contains('.') => (name, format!(".{extension}")),
        _ => (rest, String::new()),
    };
    Key { name: name.to_string(), compress, extension, item_count }
}

// replayItems - Reads the items from the store and replays.
pub fn replay_items<I: Send + Sync + 'static>(store: Arc<dyn Store<I>>, done_ch: CancellationToken) -> mpsc::Receiver<Key> {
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
    while let Err(error) = target.send_from_store(key.clone()) {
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
        let key_ch = replay_items(store, done_ch.clone());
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
