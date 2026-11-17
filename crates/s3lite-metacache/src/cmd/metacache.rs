//! PORT OF go-src/cmd/metacache.go (200 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::pkg::console;
use crate::domain::kernel::pathx;

pub type scanStatus = u8;

pub const scanStateNone: scanStatus = 0;
pub const scanStateStarted: scanStatus = 1;
pub const scanStateSuccess: scanStatus = 2;
pub const scanStateError: scanStatus = 3;

// Time in which the initiator of a scan must have reported back.
pub const metacacheMaxRunningAge: Duration = Duration::from_mins(1);

// Max time between client calls before dropping an async cache listing.
pub const metacacheMaxClientWait: Duration = Duration::from_mins(3);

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
        !self.ended.is_zero()
    }

    // worthKeeping indicates if the cache by itself is worth keeping.
    pub fn worthKeeping(&self) -> bool {
        let cache = self;
        if !cache.finished() && cache.lastUpdate.elapsed() > metacacheMaxRunningAge {
            // Not finished and update for metacacheMaxRunningAge, discard it.
            return false;
        } else if cache.finished() && cache.lastHandout.elapsed() > 5 * metacacheMaxClientWait {
            // Keep for 15 minutes after we last saw the client.
            // Since the cache is finished keeping it a bit longer doesn't hurt us.
            return false;
        } else if cache.status == scanStateError || cache.status == scanStateNone {
            // Remove failed listings after 5 minutes.
            return cache.lastUpdate.elapsed() > Duration::from_mins(5);
        }
        true
    }

    // keepAlive will continuously update lastHandout until ctx is canceled.
    // rpc is the peer that owns the cache: a remote node, or the local manager (Go: nil *peerRESTClient receiver).
    pub async fn keepAlive(self, ctx: &Ctx, rpc: MetacachePeerRef, host: Arc<dyn MetacacheHost>) {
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
                    if !m.refreshHandout(ctx, &rpc, &*host).await {
                        return;
                    }
                }
            }
        }
    }

    // refreshHandout reports the handout to the owner of the cache and takes over its state.
    // Returns false when the scan is not running any more.
    async fn refreshHandout(&mut self, ctx: &Ctx, rpc: &MetacachePeerRef, host: &dyn MetacacheHost) -> bool {
        self.lastHandout = Timestamp::now();

        let Ok(m2) = rpc.UpdateMetacacheListing(ctx, self.clone()).await else {
            if host.debug_log() {
                console::Debugln(&["error refreshing", &self.id, &Timestamp::now().to_rfc3339_secs()]);
            }
            return true;
        };
        if m2.status != scanStateStarted {
            if host.debug_log() {
                let state = m2.status.to_string();
                let now = Timestamp::now().to_rfc3339_secs();
                console::Debugln(&["returning", &self.id, "due to scan state", &state, &now]);
            }
            return false;
        }
        *self = m2;
        if host.debug_log() {
            console::Debugln(&["refreshed", &self.id, &Timestamp::now().to_rfc3339_secs()]);
        }
        true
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
    if !b.is_empty() && !b.ends_with(slashSeparator) {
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

        if update.lastHandout.is_after(self.lastHandout) {
            self.lastHandout = update.lastUpdate;
            if self.lastHandout.is_after(now) {
                self.lastHandout = now;
            }
        }
        if self.status == scanStateStarted && update.status == scanStateSuccess {
            self.ended = now;
        }

        if self.status == scanStateStarted && update.status != scanStateStarted {
            self.status = update.status;
        }

        if self.status == scanStateStarted && self.lastHandout.elapsed() > metacacheMaxClientWait {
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
    pub async fn delete(&self, ctx: &Ctx, host: &dyn MetacacheHost) {
        if self.bucket == "" || self.id == "" {
            bugLogIf(ctx, Some(&anyhow!("metacache.delete: bucket ({}) or id ({}) empty", self.bucket, self.id)), &[]);
            return;
        }
        match host.delete_all_support() {
            DeleteAllSupport::NoObjectLayer => {
                internalLogIf(ctx, Some(&anyhow!("metacache.delete: no object layer")), &[]);
            }
            DeleteAllSupport::Unsupported => {
                bugLogIf(ctx, Some(&anyhow!("metacache.delete: expected objAPI to be 'deleteAllStorager'")), &[]);
            }
            DeleteAllSupport::Supported => {
                host.delete_all(ctx, host.sys_dirs().meta(), &metacachePrefixForID(&self.bucket, &self.id)).await;
            }
        }
    }
}

