use s3lite_grid::internal::grid::*;
use s3lite_ctx::Ctx;
use s3lite_testkit::catch_panic;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// handler ids and registration
// ---------------------------------------------------------------------------

/// The stringer table of Go's `HandlerID` (internal/grid/handlers_string.go), index = wire id.
pub(super) const HANDLER_NAMES: [&str; 82] = [
    "handlerInvalid", "LockLock", "LockRLock", "LockUnlock", "LockRUnlock", "LockRefresh", "LockForceUnlock", "WalkDir",
    "StatVol", "DiskInfo", "NSScanner", "ReadXL", "ReadVersion", "DeleteFile", "DeleteVersion", "UpdateMetadata",
    "WriteMetadata", "CheckParts", "RenameData", "RenameFile", "ReadAll", "ServerVerify", "Trace", "Listen",
    "DeleteBucketMetadata", "LoadBucketMetadata", "ReloadSiteReplicationConfig", "ReloadPoolMeta", "StopRebalance", "LoadRebalanceMeta", "LoadTransitionTierConfig", "DeletePolicy",
    "LoadPolicy", "LoadPolicyMapping", "DeleteServiceAccount", "LoadServiceAccount", "DeleteUser", "LoadUser", "LoadGroup", "HealBucket",
    "MakeBucket", "HeadBucket", "DeleteBucket", "GetMetrics", "GetResourceMetrics", "GetMemInfo", "GetProcInfo", "GetOSInfo",
    "GetPartitions", "GetNetInfo", "GetCPUs", "ServerInfo", "GetSysConfig", "GetSysServices", "GetSysErrors", "GetAllBucketStats",
    "GetBucketStats", "GetSRMetrics", "GetPeerMetrics", "GetMetacacheListing", "UpdateMetacacheListing", "GetPeerBucketMetrics", "StorageInfo", "ConsoleLog",
    "ListDir", "GetLocks", "BackgroundHealStatus", "GetLastDayTierStats", "SignalService", "GetBandwidth", "WriteAll", "ListBuckets",
    "RenameDataInline", "RenameData2", "CheckParts2", "RenamePart", "ClearUploadID", "CheckParts3", "RestoreCapability", "handlerTest",
    "handlerTest2", "handlerLast",
];
