use crate::*;
use crate::prelude::*;
use crate::bucket_replication::creation_state::CreationState;

pub const THROTTLE_DEADLINE: Duration = Duration::from_secs(3600);

pub const REPLICATE_METADATA: ReplicationAction = ReplicationAction("metadata");

pub const REPLICATE_NONE: ReplicationAction = ReplicationAction("none");

pub const REPLICATE_ALL: ReplicationAction = ReplicationAction("all");

/// The headers the replication keeps in sync between a version and its replica.
pub(super) const COMPARED_HEADER_PREFIXES: [&str; 9] = [
    "Expires",
    "Cache-Control",
    "Content-Language",
    "Content-Disposition",
    "X-Amz-Object-Lock-Mode",
    "X-Amz-Object-Lock-Retain-Until-Date",
    "X-Amz-Object-Lock-Legal-Hold",
    "X-Amz-Website-Redirect-Location",
    "X-Amz-Meta-",
];

pub const CREATION_CURRENT: CreationState = CreationState(0);

pub const CREATION_STALE: CreationState = CreationState(1);

pub const CREATION_UNVERIFIED: CreationState = CreationState(2);

// Replication specific APIName
pub const REPLICATE_OBJECT_API: &str = "ReplicateObject";

pub const REPLICATE_DELETE_API: &str = "ReplicateDelete";

/// ReplicateExisting - audit trail for existing objects replication
pub const REPLICATE_EXISTING: &str = "replicate:existing";

/// ReplicateExistingDelete - audit trail for delete replication triggered for existing delete markers
pub const REPLICATE_EXISTING_DELETE: &str = "replicate:existing:delete";

/// ReplicateMRF - audit trail for replication from Most Recent Failures (MRF) queue
pub const REPLICATE_MRF: &str = "replicate:mrf";

/// ReplicateIncomingDelete - audit trail of inline replication of deletes.
pub const REPLICATE_INCOMING_DELETE: &str = "replicate:incoming:delete";

/// ReplicateHeal - audit trail for healing of failed/pending replications
pub const REPLICATE_HEAL: &str = "replicate:heal";

/// ReplicateHealDelete - audit trail of healing of failed/pending delete replications.
pub const REPLICATE_HEAL_DELETE: &str = "replicate:heal:delete";

/// WorkerMinLimit min number of workers per node for "slow" mode
pub const WORKER_MIN_LIMIT: usize = 50;

/// WorkerAutoDefault is default number of workers for "auto" mode
pub const WORKER_AUTO_DEFAULT: usize = 100;

/// MRFWorkerMaxLimit max number of mrf workers per node for "fast" mode
pub const MRF_WORKER_MAX_LIMIT: usize = 8;

/// MRFWorkerMinLimit min number of mrf workers per node for "slow" mode
pub const MRF_WORKER_MIN_LIMIT: usize = 2;

/// MRFWorkerAutoDefault is default number of mrf workers for "auto" mode
pub const MRF_WORKER_AUTO_DEFAULT: usize = 4;

pub const RESYNC_TIME_INTERVAL: Duration = Duration::from_secs(60);

/// limit of number of bucket resyncs is progress at any given time
pub const RESYNC_WORKER_CNT: usize = 10;

/// number of parallel resync ops per bucket
pub const RESYNC_PARALLEL_ROUTINES: usize = 10;

/// The versions one resync worker may have waiting for it before the resync has to wait.
pub const RESYNC_WORKER_INBOX: usize = 100;

pub const MRF_SAVE_INTERVAL: Duration = Duration::from_secs(5 * 60);

pub const MRF_QUEUE_INTERVAL: Duration = Duration::from_secs(5 * 60 + 60);

// A minute higher than save interval

pub const MRF_RETRY_LIMIT: i32 = 3;

// max number of retries before letting scanner catch up on this object version
pub const MRF_MAX_ENTRIES: usize = 1000000;

/// ReplicateILMDelete - audit trail of the replication of a delete that a lifecycle expiry made.
pub const REPLICATE_ILM_DELETE: &str = "replicate:ilm:delete";
