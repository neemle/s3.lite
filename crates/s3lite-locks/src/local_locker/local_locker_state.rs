use s3lite_dsync as dsync;
use s3lite_dsync;
use std::time::Duration;
use std::collections::{HashMap, HashSet};
use crate::local_locker::constants::LISTING_LOCK_WAIT_LIMIT;
use crate::local_locker::lock_requester_info::LockRequesterInfo;
use crate::local_locker::lock_listing::{is_listing_read_lock, is_write_lock, now_nanos};
use crate::local_locker::uid_index::UidIndex;
use crate::local_locker::holder_tally::HolderTally;
use crate::local_locker::lock_attempt::LockAttempt;
use crate::local_locker::lock_kind::LockKind;
use crate::local_locker::removal::Removal;

// Fields of localLocker that the reference protects with `mutex`: the lock table and its uid index. The two stay in
// step through the methods below, which are the only writers.
#[derive(Default)]
pub struct LocalLockerState {
    pub lock_map: HashMap<String, Vec<LockRequesterInfo>>,
    pub uid_index: UidIndex,
    // Protected by mutex. These waiters are not included in waitMutex.
    pub listing_waiters: i64,
}

impl LocalLockerState {
pub fn with_capacity(capacity: usize) -> Self {
        Self { lock_map: HashMap::with_capacity(capacity), uid_index: UidIndex::with_capacity(capacity), listing_waiters: 0 }
    }

pub fn can_take_lock(&self, resources: &[String]) -> bool {
        resources.iter().all(|resource| !self.lock_map.contains_key(resource))
    }

// No locks held on the all resources, so claim write
    // lock on all resources at once. A resource named twice is claimed once.
    pub fn grant_write_lock(&mut self, args: &dsync::LockArgs) {
        let now_nano = now_nanos();
        let mut seen = HashSet::new();
        let resources: Vec<&String> = args.resources.iter().filter(|resource| seen.insert(resource.as_str())).collect();
        for resource in &resources {
            self.lock_map.insert((*resource).clone(), vec![
                LockRequesterInfo {
                    name: (*resource).clone(),
                    writer: true,
                    source: args.source.clone(),
                    owner: args.owner.clone(),
                    uid: args.uid.clone(),
                    timestamp: now_nano,
                    time_last_refresh: now_nano,
                    group: resources.len() > 1,
                    quorum: args.quorum.unwrap_or_default(),
                },
            ]);
            self.uid_index.add(&args.uid, resource);
        }
    }

pub fn grant_read_lock(&mut self, resource: &str, args: &dsync::LockArgs) -> bool {
        let now_nano = now_nanos();
        let requester = LockRequesterInfo {
            name: resource.to_string(),
            writer: false,
            source: args.source.clone(),
            owner: args.owner.clone(),
            uid: args.uid.clone(),
            timestamp: now_nano,
            time_last_refresh: now_nano,
            quorum: args.quorum.unwrap_or_default(),
            ..Default::default()
        };
        match self.lock_map.get_mut(resource) {
            // Unless there is a write lock
            Some(holders) if is_write_lock(holders) => return false,
            Some(holders) => holders.push(requester),
            // No locks held on the given name, so claim (first) read lock
            None => {
                self.lock_map.insert(resource.to_string(), vec![requester]);
            }
        }
        self.uid_index.add(&args.uid, resource);
        true
    }

// removeEntry based on the uid of the lock message, removes a single entry from the
    // lockRequesterInfo array or the whole array from the map (in case of a write lock
    // or last read lock)
    // UID and optionally owner must match for entries to be deleted.
    pub fn remove_entry(&mut self, name: &str, args: &dsync::LockArgs, kind: LockKind) -> Removal {
        let Some(holders) = self.lock_map.get_mut(name) else {
            return Removal::NotHeld;
        };
        if is_write_lock(holders) != (kind == LockKind::Write) {
            return Removal::OtherKind;
        }
        // Find correct entry to remove based on uid.
        let Some(position) = holders.iter().position(|entry| entry.uid == args.uid && (args.owner.is_empty() || entry.owner == args.owner)) else {
            return Removal::NoMatch;
        };
        holders.remove(position);
        if holders.is_empty() {
            self.lock_map.remove(name);
        }
        self.uid_index.remove(&args.uid, name);
        Removal::Removed
    }

// Every holder of the resources loses its entry, whoever owns it (a forced unlock by resource).
    pub fn force_unlock_resources(&mut self, resources: &[String]) {
        for resource in resources {
            for holder in self.lock_map.remove(resource).into_iter().flatten() {
                self.uid_index.remove(&holder.uid, resource);
            }
        }
    }

// Every resource held under the uid loses the uid's entries (a forced unlock by uid); true when there was one.
    pub fn force_unlock_uid(&mut self, uid: &str) -> bool {
        let Some(resources) = self.uid_index.take(uid) else {
            return false;
        };
        for resource in &resources {
            let mut holders = self.lock_map.remove(resource).unwrap_or_default();
            holders.retain(|holder| holder.uid != uid);
            if !holders.is_empty() {
                self.lock_map.insert(resource.clone(), holders);
            }
        }
        true
    }

// Stamps the refresh time on every resource held under the uid; false when the uid is unknown.
    pub fn refresh(&mut self, uid: &str) -> bool {
        let Some(resources) = self.uid_index.resources_of(uid) else {
            return false;
        };
        let now_nano = now_nanos();
        for resource in resources {
            for holder in self.lock_map.get_mut(resource).into_iter().flatten().filter(|holder| holder.uid == uid) {
                holder.time_last_refresh = now_nano;
            }
        }
        true
    }

// Drops every entry that was not refreshed within the interval and counts the readers and writers left.
    pub fn expire_older_than(&mut self, interval: Duration) -> HolderTally {
        let mut tally = HolderTally::default();
        let now_nano = now_nanos();
        let interval_nanos = interval.as_nanos() as i64;
        for (name, holders) in std::mem::take(&mut self.lock_map) {
            let (fresh, stale): (Vec<LockRequesterInfo>, Vec<LockRequesterInfo>) = holders.into_iter().partition(|holder| now_nano - holder.time_last_refresh <= interval_nanos);
            for holder in &stale {
                self.uid_index.remove(&holder.uid, &name);
            }
            for holder in &fresh {
                tally.count(holder);
            }
            if !fresh.is_empty() {
                self.lock_map.insert(name, fresh);
            }
        }
        tally
    }

// The write lock attempt of lockExclusive: grant, refuse, or ask the caller to wait once.
    pub fn attempt_write_lock(&mut self, args: &dsync::LockArgs) -> LockAttempt {
        if self.can_take_lock(&args.resources) {
            self.grant_write_lock(args);
            return LockAttempt::Settled(true);
        }
        // Only a single-resource write blocked exclusively by listing recovery
        // readers gets a short, bounded opportunity to succeed in this attempt.
        if args.resources.len() != 1 || self.listing_waiters >= LISTING_LOCK_WAIT_LIMIT || !self.lock_map.get(&args.resources[0]).is_some_and(|holders| is_listing_read_lock(holders)) {
            return LockAttempt::Settled(false);
        }
        self.listing_waiters += 1;
        LockAttempt::AwaitListingRecovery
    }

// The read lock attempt of rLock: grant, or ask the caller to wait once.
    pub fn attempt_read_lock(&mut self, resource: &str, args: &dsync::LockArgs) -> LockAttempt {
        let blocked_by_writer = self.lock_map.get(resource).is_some_and(|holders| is_write_lock(holders));
        let listing_read = is_listing_read_lock(&[LockRequesterInfo { source: args.source.clone(), ..Default::default() }]);
        if !(blocked_by_writer && self.listing_waiters < LISTING_LOCK_WAIT_LIMIT && listing_read) {
            return LockAttempt::Settled(self.grant_read_lock(resource, args));
        }
        // Only a positively identified listing read blocked by a writer may
        // wait once. A long or replacement writer still rejects normally.
        self.listing_waiters += 1;
        LockAttempt::AwaitListingRecovery
    }
}
