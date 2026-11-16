//! PORT OF go-src/internal/store/store.go (189 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use super::*;
use crate::prelude::*;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

// xioutil "internal/ioutil"
use crate::internal::ioutil as xioutil;

pub const retryInterval: Duration = Duration::from_secs(3);

// type logger = func(ctx context.Context, err error, id string, errKind ...any)
pub type logger = crate::internal::logger::LogOnce;

// Target - store target interface
pub trait StoreTarget: Send + Sync {
    fn Name(&self) -> String;
    fn SendFromStore(&self, key: Key) -> Result<()>;
}

pub use StoreTarget as Target;

// Store - Used to persist items.
pub trait Store<I>: Send + Sync {
    fn Put(&self, item: I) -> Result<Key>;
    fn PutMultiple(&self, item: Vec<I>) -> Result<Key>;
    fn Get(&self, key: &Key) -> Result<I>;
    fn GetMultiple(&self, key: &Key) -> Result<Vec<I>>;
    fn GetRaw(&self, key: &Key) -> Result<Vec<u8>>;
    fn PutRaw(&self, b: Vec<u8>) -> Result<Key>;
    fn Len(&self) -> i32;
    fn List(&self) -> Vec<Key>;
    fn Del(&self, key: &Key) -> Result<()>;
    fn Open(&self) -> Result<()>;
    fn Delete(&self) -> Result<()>;
}

// Key denotes the key present in the store.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Key {
    pub Name: String,
    pub Compress: bool,
    pub Extension: String,
    pub ItemCount: i32,
}

impl Key {
    // String returns the filepath name
    pub fn String(&self) -> String {
        let mut keyStr = self.Name.clone();
        if self.ItemCount > 1 {
            keyStr = format!("{}:{}", self.ItemCount, self.Name);
        }
        keyStr
            + &self.Extension
            + &(|| -> String {
                if self.Compress {
                    return compressExt.to_string();
                }
                String::new()
            })()
    }
}

pub fn getItemCount(k: &str) -> (i32, Option<Error>) {
    let count = 1;
    let v: Vec<&str> = k.split(':').collect();
    if v.len() == 2 {
        return match v[0].parse::<i32>() {
            Ok(n) => (n, None),
            Err(e) => (0, Some(anyhow!(e))),
        };
    }
    (count, None)
}

pub fn parseKey(k: &str) -> Key {
    let mut key = Key::default();
    key.Name = k.to_string();
    if k.ends_with(compressExt) {
        key.Compress = true;
        key.Name = key.Name.strip_suffix(compressExt).unwrap_or(&key.Name).to_string();
    }
    key.ItemCount = getItemCount(k).0;
    if key.ItemCount > 1 {
        let p = format!("{}:", key.ItemCount);
        key.Name = key.Name.strip_prefix(p.as_str()).unwrap_or(&key.Name).to_string();
    }
    let vals: Vec<&str> = key.Name.split('.').collect();
    if vals.len() == 2 {
        key.Extension = format!(".{}", vals[1]);
        key.Name = key.Name.strip_suffix(key.Extension.as_str()).unwrap_or(&key.Name).to_string();
    }
    key
}

// replayItems - Reads the items from the store and replays.
pub fn replayItems<I: Send + Sync + 'static>(
    store: Arc<dyn Store<I>>,
    doneCh: CancellationToken,
    log: logger,
    id: String,
) -> mpsc::Receiver<Key> {
    let (keyCh, rx) = mpsc::channel::<Key>(1);

    tokio::spawn(async move {
        // defer xioutil.SafeClose(keyCh): keyCh sender dropped on return

        let mut retryTicker = tokio::time::interval_at(tokio::time::Instant::now() + retryInterval, retryInterval);

        loop {
            for key in store.List() {
                tokio::select! {
                    _ = keyCh.send(key) => {
                        // Get next key.
                    }
                    _ = doneCh.cancelled() => {
                        return;
                    }
                }
            }

            tokio::select! {
                _ = retryTicker.tick() => {}
                _ = doneCh.cancelled() => {
                    return;
                }
            }
        }
    });

    rx
}

// sendKey - send := func(key Key) bool of sendItems: replays one key until it succeeds; false when done.
async fn sendKey(target: &Arc<dyn Target>, key: Key, doneCh: &CancellationToken, logger: &logger, retryTicker: &mut tokio::time::Interval) -> bool {
    loop {
        let err = target.SendFromStore(key.clone());
        let err = match err {
            Ok(()) => break,
            Err(e) => e,
        };

        logger(
            &Ctx::background(),
            Some(&anyhow!("unable to send log entry to '{}' err '{}'", target.Name(), err)),
            &target.Name(),
            &[],
        );

        tokio::select! {
            // Retrying after 3secs back-off
            _ = retryTicker.tick() => {}
            _ = doneCh.cancelled() => {
                return false;
            }
        }
    }
    true
}

// sendItems - Reads items from the store and re-plays.
pub async fn sendItems(target: Arc<dyn Target>, mut keyCh: mpsc::Receiver<Key>, doneCh: CancellationToken, logger: logger) {
    let mut retryTicker = tokio::time::interval_at(tokio::time::Instant::now() + retryInterval, retryInterval);

    loop {
        tokio::select! {
            key = keyCh.recv() => {
                let key = match key {
                    Some(k) => k,
                    None => return,
                };

                if !sendKey(&target, key, &doneCh, &logger, &mut retryTicker).await {
                    return;
                }
            }
            _ = doneCh.cancelled() => {
                return;
            }
        }
    }
}

// StreamItems reads the keys from the store and replays the corresponding item to the target.
pub fn StreamItems<I: Send + Sync + 'static>(
    store: Arc<dyn Store<I>>,
    target: Arc<dyn Target>,
    doneCh: CancellationToken,
    logger: logger,
) {
    tokio::spawn(async move {
        let keyCh = replayItems(store, doneCh.clone(), logger.clone(), target.Name());
        sendItems(target, keyCh, doneCh, logger).await;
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
