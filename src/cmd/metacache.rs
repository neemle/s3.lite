//! PORT OF go-src/cmd/metacache.go (200 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::pkg::console;
use crate::vendor::time;
use crate::domain::kernel::pathx;
use crate::vendor::time::GoTime;

pub type scanStatus = u8;

pub const scanStateNone: scanStatus = 0;
pub const scanStateStarted: scanStatus = 1;
pub const scanStateSuccess: scanStatus = 2;
pub const scanStateError: scanStatus = 3;

// Time in which the initiator of a scan must have reported back.
pub const metacacheMaxRunningAge: Duration = Duration::from_secs(60);

// Max time between client calls before dropping an async cache listing.
pub const metacacheMaxClientWait: Duration = Duration::from_secs(3 * 60);

// metacacheBlockSize is the number of file/directory entries to have in each block.
pub const metacacheBlockSize: usize = 5000;

// metacacheSharePrefix controls whether prefixes on dirty paths are always shared.
// This will make `test/a` and `test/b` share listings if they are concurrent.
// Enabling this will make cache sharing more likely and cause less IO,
// but may cause additional latency to some calls.
pub const metacacheSharePrefix: bool = false;

//go:generate msgp -file $GOFILE -unexported

// metacache contains a tracked cache entry.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct metacache {
    // do not re-arrange the struct this struct has been ordered to use less
    // space - if you do so please run https://github.com/orijtech/structslop
    // and verify if your changes are optimal.
    #[serde(rename = "end")]
    pub ended: Timestamp,
    #[serde(rename = "st")]
    pub started: Timestamp,
    #[serde(rename = "lh")]
    pub lastHandout: Timestamp,
    #[serde(rename = "u")]
    pub lastUpdate: Timestamp,
    #[serde(rename = "b")]
    pub bucket: String,
    #[serde(rename = "flt")]
    pub filter: String,
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "err")]
    pub error: String,
    #[serde(rename = "root")]
    pub root: String,
    #[serde(rename = "fnf")]
    pub fileNotFound: bool,
    #[serde(rename = "stat")]
    pub status: scanStatus,
    #[serde(rename = "rec")]
    pub recursive: bool,
    #[serde(rename = "v")]
    pub dataVersion: u8,
}

impl metacache {
    pub fn finished(&self) -> bool {
        !self.ended.IsZero()
    }

    // worthKeeping indicates if the cache by itself is worth keeping.
    pub fn worthKeeping(&self) -> bool {
        let cache = self;
        if !cache.finished() && time::Since(cache.lastUpdate) > metacacheMaxRunningAge {
            // Not finished and update for metacacheMaxRunningAge, discard it.
            return false;
        } else if cache.finished() && time::Since(cache.lastHandout) > 5 * metacacheMaxClientWait {
            // Keep for 15 minutes after we last saw the client.
            // Since the cache is finished keeping it a bit longer doesn't hurt us.
            return false;
        } else if cache.status == scanStateError || cache.status == scanStateNone {
            // Remove failed listings after 5 minutes.
            return time::Since(cache.lastUpdate) > Duration::from_secs(5 * 60);
        }
        true
    }

    // keepAlive will continuously update lastHandout until ctx is canceled.
    // rpc is nil (None) for the local peer, in which case the local manager is used (Go: nil *peerRESTClient receiver).
    pub async fn keepAlive(self, ctx: &Ctx, rpc: Option<Arc<peerRESTClient>>) {
        // we intentionally operate on a copy of m, so we can update without locks.
        let mut m = self;
        let period = metacacheMaxClientWait / 10;
        let mut t = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
        loop {
            tokio::select! {
                _ = ctx.cancelled() => {
                    // Request is done, stop updating.
                    return;
                }
                _ = t.tick() => {
                    m.lastHandout = Timestamp::now();

                    let upd = match &rpc {
                        Some(rpc) => peerRESTClient::UpdateMetacacheListing(Some(rpc.as_ref()), ctx, m.clone()).await,
                        None => localMetacacheMgr.updateCacheEntry(m.clone()).await,
                    };
                    match upd {
                        Ok(m2) => {
                            if m2.status != scanStateStarted {
                                if *serverDebugLog {
                                    console::Debugln(&["returning", &m.id, "due to scan state", &m2.status.to_string(), &Timestamp::now().Format(time::RFC3339)]);
                                }
                                return;
                            }
                            m = m2;
                            if *serverDebugLog {
                                console::Debugln(&["refreshed", &m.id, &Timestamp::now().Format(time::RFC3339)]);
                            }
                        }
                        Err(_) => {
                            if *serverDebugLog {
                                console::Debugln(&["error refreshing", &m.id, &Timestamp::now().Format(time::RFC3339)]);
                            }
                        }
                    }
                }
            }
        }
    }
}

// baseDirFromPrefix will return the base directory given an object path.
// For example an object with name prefix/folder/object.ext will return `prefix/folder/`.
pub fn baseDirFromPrefix(prefix: &str) -> String {
    let mut b = pathx::dir(prefix);
    if b == "." || b == "./" || b == "/" {
        b = String::new();
    }
    if !prefix.contains(slashSeparator) {
        b = String::new();
    }
    if b.len() > 0 && !b.ends_with(slashSeparator) {
        b += slashSeparator;
    }
    b
}

impl metacache {
    // update cache with new status.
    // The updates are conditional so multiple callers can update with different states.
    pub fn update(&mut self, update: metacache) {
        let now = UTCNow();
        self.lastUpdate = now;

        if update.lastHandout.After(self.lastHandout) {
            self.lastHandout = update.lastUpdate;
            if self.lastHandout.After(now) {
                self.lastHandout = now;
            }
        }
        if self.status == scanStateStarted && update.status == scanStateSuccess {
            self.ended = now;
        }

        if self.status == scanStateStarted && update.status != scanStateStarted {
            self.status = update.status;
        }

        if self.status == scanStateStarted && time::Since(self.lastHandout) > metacacheMaxClientWait {
            // Drop if client hasn't been seen for 3 minutes.
            self.status = scanStateError;
            self.error = "client not seen".to_string();
        }

        if self.error == "" && update.error != "" {
            self.error = update.error.clone();
            self.status = scanStateError;
            self.ended = now;
        }
        self.fileNotFound = self.fileNotFound || update.fileNotFound;
    }

    // delete all cache data on disks.
    pub async fn delete(&self, ctx: &Ctx) {
        if self.bucket == "" || self.id == "" {
            bugLogIf(ctx, Some(&anyhow!("metacache.delete: bucket ({}) or id ({}) empty", self.bucket, self.id)), &[]);
            return;
        }
        let objAPI = newObjectLayerFn();
        if objAPI.is_none() {
            internalLogIf(ctx, Some(&anyhow!("metacache.delete: no object layer")), &[]);
            return;
        }
        let objAPI = objAPI.unwrap();
        // TODO(port): Go type assertion objAPI.(deleteAllStorager)
        let ez = match objAPI.as_any().downcast_ref::<erasureServerPools>() {
            Some(ez) => ez,
            None => {
                bugLogIf(ctx, Some(&anyhow!("metacache.delete: expected objAPI to be 'deleteAllStorager'")), &[]);
                return;
            }
        };
        ez.deleteAll(ctx, sysMetaBucket, &metacachePrefixForID(&self.bucket, &self.id)).await;
    }
}

crate::impl_RoundTripper_serde!(metacache);
