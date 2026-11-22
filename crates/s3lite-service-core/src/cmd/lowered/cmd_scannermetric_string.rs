//! Items lowered out of `cmd/scannermetric_string` so that the crates form a DAG (services split, phase A).



use crate::cmd::ScannerMetric;
pub(crate) const _SCANNER_METRIC_NAME: &str = "ReadMetadataCheckMissingSaveUsageApplyAllApplyVersionTierObjSweepHealCheckILMCheckReplicationYieldCleanAbandonedApplyNonCurrentHealAbandonedVersionStartTraceScanObjectHealAbandonedObjectLastRealtimeScanFolderScanCycleScanBucketDriveCompactFolderLast";

pub(crate) const _SCANNER_METRIC_INDEX: [u8; 23] = [0, 12, 24, 33, 41, 53, 65, 74, 77, 93, 98, 112, 127, 147, 157, 167, 186, 198, 208, 217, 232, 245, 249];

impl ScannerMetric {
    pub fn string(&self) -> String {
        let i = (*self as u8) as i64;
        let index = i as i64 - 0;
        if i < 0 || index >= (_SCANNER_METRIC_INDEX.len() as i64) - 1 {
            return "scannerMetric(".to_string() + &i.to_string() + ")";
        }
        let index = index as usize;
        _SCANNER_METRIC_NAME[_SCANNER_METRIC_INDEX[index] as usize.._SCANNER_METRIC_INDEX[index + 1] as usize].to_string()
    }
}

impl std::fmt::Display for ScannerMetric {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}
