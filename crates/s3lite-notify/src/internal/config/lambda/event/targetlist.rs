//! PORT OF go-src/internal/config/lambda/event/targetlist.go (188 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use async_trait::async_trait;

// Target - lambda target interface
#[async_trait]
pub trait Target: Send + Sync {
    fn ID(&self) -> TargetID;
    async fn IsActive(&self) -> Result<bool>;
    async fn Send(&self, event: Event) -> Result<reqwest::Response>;
    fn Stat(&self) -> TargetStat;
    async fn Close(&self) -> Result<()>;
}

// TargetStats is a collection of stats for multiple targets.
#[derive(Clone, Debug, Default)]
pub struct TargetStats {
    pub TargetStats: HashMap<String, TargetStat>,
}

// TargetStat is the stats of a single target.
#[derive(Clone, Debug, Default)]
pub struct TargetStat {
    pub ID: TargetID,
    pub ActiveRequests: i64,
    pub TotalRequests: i64,
    pub FailedRequests: i64,
}

// TargetList - holds list of targets indexed by target ID.
pub struct TargetList {
    // sync.RWMutex embedded in Go; guards targets
    pub targets: parking_lot::RwLock<HashMap<TargetID, Arc<dyn Target>>>,
}

impl TargetList {
    // Add - adds unique target to target list.
    pub fn Add(&self, targets: Vec<Arc<dyn Target>>) -> Result<()> {
        let mut list = self.targets.write();

        for target in targets {
            if list.contains_key(&target.ID()) {
                return Err(anyhow!("target {} already exists", target.ID()));
            }
            list.insert(target.ID(), target);
        }

        Ok(())
    }

    // Lookup - checks whether target by target ID exists is valid or not.
    pub fn Lookup(&self, arnStr: &str) -> Result<Arc<dyn Target>> {
        let list = self.targets.read();

        let arn = ParseARN(arnStr)?;

        match list.get(&arn.TargetID) {
            Some(id) => Ok(id.clone()),
            None => Err(ErrARNNotFound::default().into()),
        }
    }
}

// TargetIDResult returns result of Remove/Send operation, sets err if
// any for the associated TargetID
pub struct TargetIDResult {
    // ID where the remove or send were initiated.
    pub ID: TargetID,
    // Stores any error while removing a target or while sending an event.
    pub Err: Option<Error>,
}

impl TargetList {
    // Remove - closes and removes targets by given target IDs.
    pub async fn Remove(&self, targetIDSet: TargetIDSet) {
        let mut list = self.targets.write();

        for id in targetIDSet.iter() {
            if let Some(target) = list.remove(id) {
                // target.Close() -- result ignored
                // TODO(port): Close is async in the Rust trait; spawn it since we hold a sync lock
                tokio::spawn(async move {
                    let _ = target.Close().await;
                });
            }
        }
    }

    // Targets - list all targets
    // NOTE: Go handles a nil *TargetList (returns empty); callers with Option<&TargetList> should do the same.
    pub fn Targets(&self) -> Vec<Arc<dyn Target>> {
        let list = self.targets.read();

        let mut targets: Vec<Arc<dyn Target>> = Vec::with_capacity(list.len());
        for (_, tgt) in list.iter() {
            targets.push(tgt.clone());
        }

        targets
    }

    // Empty returns true if targetList is empty.
    pub fn Empty(&self) -> bool {
        let list = self.targets.read();

        list.len() == 0
    }

    // List - returns available target IDs.
    pub fn List(&self, region: &str) -> Vec<ARN> {
        let list = self.targets.read();

        let mut keys: Vec<ARN> = Vec::with_capacity(list.len());
        for (k, _) in list.iter() {
            keys.push(k.ToARN(region));
        }

        keys
    }

    // TargetMap - returns available targets.
    pub fn TargetMap(&self) -> HashMap<TargetID, Arc<dyn Target>> {
        let list = self.targets.read();

        let mut ntargets: HashMap<TargetID, Arc<dyn Target>> = HashMap::with_capacity(list.len());
        ntargets.extend(list.iter().map(|(k, v)| (k.clone(), v.clone())));
        ntargets
    }

    // Send - sends events to targets identified by target IDs.
    pub async fn Send(&self, event: Event, id: TargetID) -> Result<reqwest::Response> {
        let target = {
            let list = self.targets.read();
            list.get(&id).cloned()
        };
        if let Some(target) = target {
            return target.Send(event).await;
        }
        Err(ErrARNNotFound::default().into())
    }

    // Stats returns stats for targets.
    // NOTE: Go handles a nil *TargetList (returns empty stats).
    pub fn Stats(&self) -> TargetStats {
        let mut t = TargetStats::default();
        let list = self.targets.read();
        t.TargetStats = HashMap::with_capacity(list.len());
        for (id, target) in list.iter() {
            t.TargetStats.insert(id.String().replace(":", "_"), target.Stat());
        }
        t
    }
}

// NewTargetList - creates TargetList.
pub fn NewTargetList() -> TargetList {
    TargetList {
        targets: parking_lot::RwLock::new(HashMap::new()),
    }
}
