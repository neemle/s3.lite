use crate::cmd::ScannerMetric::{
    ScannerMetricApplyAll, ScannerMetricApplyNonCurrent, ScannerMetricApplyVersion,
    ScannerMetricCheckMissing, ScannerMetricCheckReplication, ScannerMetricCleanAbandoned,
    ScannerMetricCompactFolder, ScannerMetricHealAbandonedObject,
    ScannerMetricHealAbandonedVersion, ScannerMetricHealCheck, ScannerMetricILM,
    ScannerMetricLast, ScannerMetricLastRealtime, ScannerMetricReadMetadata,
    ScannerMetricSaveUsage, ScannerMetricScanBucketDrive, ScannerMetricScanCycle,
    ScannerMetricScanFolder, ScannerMetricScanObject, ScannerMetricStartTrace,
    ScannerMetricTierObjSweep, ScannerMetricYield,
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
#[repr(u8)]
pub enum ScannerMetric {
    // START Realtime metrics, that only to records
    // last minute latencies and total operation count.
    ScannerMetricReadMetadata = 0,
    ScannerMetricCheckMissing,
    ScannerMetricSaveUsage,
    ScannerMetricApplyAll,
    ScannerMetricApplyVersion,
    ScannerMetricTierObjSweep,
    ScannerMetricHealCheck,
    ScannerMetricILM,
    ScannerMetricCheckReplication,
    ScannerMetricYield,
    ScannerMetricCleanAbandoned,
    ScannerMetricApplyNonCurrent,
    ScannerMetricHealAbandonedVersion,

    // START Trace metrics:
    ScannerMetricStartTrace,
    ScannerMetricScanObject, // Scan object. All operations included.
    ScannerMetricHealAbandonedObject,

    // END realtime metrics:
    ScannerMetricLastRealtime,

    // Trace only metrics:
    ScannerMetricScanFolder,      // Scan a folder on disk, recursively.
    ScannerMetricScanCycle,       // Full cycle, cluster global
    ScannerMetricScanBucketDrive, // Single bucket on one drive
    ScannerMetricCompactFolder,   // Folder compacted.

    // Must be last:
    ScannerMetricLast,
}

impl ScannerMetric {
/// Every metric that has a counter, in the order of the discriminants.
    pub const ALL: [ScannerMetric; ScannerMetricLast as usize] = [
        ScannerMetricReadMetadata,
        ScannerMetricCheckMissing,
        ScannerMetricSaveUsage,
        ScannerMetricApplyAll,
        ScannerMetricApplyVersion,
        ScannerMetricTierObjSweep,
        ScannerMetricHealCheck,
        ScannerMetricILM,
        ScannerMetricCheckReplication,
        ScannerMetricYield,
        ScannerMetricCleanAbandoned,
        ScannerMetricApplyNonCurrent,
        ScannerMetricHealAbandonedVersion,
        ScannerMetricStartTrace,
        ScannerMetricScanObject,
        ScannerMetricHealAbandonedObject,
        ScannerMetricLastRealtime,
        ScannerMetricScanFolder,
        ScannerMetricScanCycle,
        ScannerMetricScanBucketDrive,
        ScannerMetricCompactFolder,
    ];
}
