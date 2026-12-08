#![warn(unused_must_use)]
use crate::internal::grid::handlers::{
    HANDLER_BACKGROUND_HEAL_STATUS, HANDLER_CHECK_PARTS, HANDLER_CHECK_PARTS2,
    HANDLER_CHECK_PARTS3, HANDLER_CLEAR_UPLOAD_ID, HANDLER_CONSOLE_LOG, HANDLER_DELETE_BUCKET,
    HANDLER_DELETE_BUCKET_METADATA, HANDLER_DELETE_FILE, HANDLER_DELETE_POLICY,
    HANDLER_DELETE_SERVICE_ACCOUNT, HANDLER_DELETE_USER, HANDLER_DELETE_VERSION, HANDLER_DISK_INFO,
    HANDLER_GET_ALL_BUCKET_STATS, HANDLER_GET_BANDWIDTH, HANDLER_GET_BUCKET_STATS,
    HANDLER_GET_CP_US, HANDLER_GET_LAST_DAY_TIER_STATS, HANDLER_GET_LOCKS, HANDLER_GET_MEM_INFO,
    HANDLER_GET_METACACHE_LISTING, HANDLER_GET_METRICS, HANDLER_GET_NET_INFO, HANDLER_GET_OS_INFO,
    HANDLER_GET_PARTITIONS, HANDLER_GET_PEER_BUCKET_METRICS, HANDLER_GET_PEER_METRICS,
    HANDLER_GET_PROC_INFO, HANDLER_GET_RESOURCE_METRICS, HANDLER_GET_SR_METRICS,
    HANDLER_GET_SYS_CONFIG, HANDLER_GET_SYS_ERRORS, HANDLER_GET_SYS_SERVICES, HANDLER_HEAD_BUCKET,
    HANDLER_HEAL_BUCKET, HANDLER_INVALID, HANDLER_LAST, HANDLER_LISTEN, HANDLER_LIST_BUCKETS,
    HANDLER_LIST_DIR, HANDLER_LOAD_BUCKET_METADATA, HANDLER_LOAD_GROUP, HANDLER_LOAD_POLICY,
    HANDLER_LOAD_POLICY_MAPPING, HANDLER_LOAD_REBALANCE_META, HANDLER_LOAD_SERVICE_ACCOUNT,
    HANDLER_LOAD_TRANSITION_TIER_CONFIG, HANDLER_LOAD_USER, HANDLER_LOCK_FORCE_UNLOCK,
    HANDLER_LOCK_LOCK, HANDLER_LOCK_REFRESH, HANDLER_LOCK_R_LOCK, HANDLER_LOCK_R_UNLOCK,
    HANDLER_LOCK_UNLOCK, HANDLER_MAKE_BUCKET, HANDLER_NS_SCANNER, HANDLER_READ_ALL,
    HANDLER_READ_VERSION, HANDLER_READ_XL, HANDLER_RELOAD_POOL_META,
    HANDLER_RELOAD_SITE_REPLICATION_CONFIG, HANDLER_RENAME_DATA, HANDLER_RENAME_DATA2,
    HANDLER_RENAME_DATA_INLINE, HANDLER_RENAME_FILE, HANDLER_RENAME_PART,
    HANDLER_RESTORE_CAPABILITY, HANDLER_SERVER_INFO, HANDLER_SERVER_VERIFY, HANDLER_SIGNAL_SERVICE,
    HANDLER_STAT_VOL, HANDLER_STOP_REBALANCE, HANDLER_STORAGE_INFO, HANDLER_TEST, HANDLER_TEST2,
    HANDLER_TRACE, HANDLER_UPDATE_METACACHE_LISTING, HANDLER_UPDATE_METADATA, HANDLER_WALK_DIR,
    HANDLER_WRITE_ALL, HANDLER_WRITE_METADATA,
};
use crate::internal::grid::msg::HandlerID;

// func _() { // An "invalid array index" compiler error signifies that the constant values have changed.
// Re-run the stringer command to generate them again.
const _: () = {
    // var x [1]struct{}
    assert!(HANDLER_INVALID.0 == 0);
    assert!(HANDLER_LOCK_LOCK.0 == 1);
    assert!(HANDLER_LOCK_R_LOCK.0 == 2);
    assert!(HANDLER_LOCK_UNLOCK.0 == 3);
    assert!(HANDLER_LOCK_R_UNLOCK.0 == 4);
    assert!(HANDLER_LOCK_REFRESH.0 == 5);
    assert!(HANDLER_LOCK_FORCE_UNLOCK.0 == 6);
    assert!(HANDLER_WALK_DIR.0 == 7);
    assert!(HANDLER_STAT_VOL.0 == 8);
    assert!(HANDLER_DISK_INFO.0 == 9);
    assert!(HANDLER_NS_SCANNER.0 == 10);
    assert!(HANDLER_READ_XL.0 == 11);
    assert!(HANDLER_READ_VERSION.0 == 12);
    assert!(HANDLER_DELETE_FILE.0 == 13);
    assert!(HANDLER_DELETE_VERSION.0 == 14);
    assert!(HANDLER_UPDATE_METADATA.0 == 15);
    assert!(HANDLER_WRITE_METADATA.0 == 16);
    assert!(HANDLER_CHECK_PARTS.0 == 17);
    assert!(HANDLER_RENAME_DATA.0 == 18);
    assert!(HANDLER_RENAME_FILE.0 == 19);
    assert!(HANDLER_READ_ALL.0 == 20);
    assert!(HANDLER_SERVER_VERIFY.0 == 21);
    assert!(HANDLER_TRACE.0 == 22);
    assert!(HANDLER_LISTEN.0 == 23);
    assert!(HANDLER_DELETE_BUCKET_METADATA.0 == 24);
    assert!(HANDLER_LOAD_BUCKET_METADATA.0 == 25);
    assert!(HANDLER_RELOAD_SITE_REPLICATION_CONFIG.0 == 26);
    assert!(HANDLER_RELOAD_POOL_META.0 == 27);
    assert!(HANDLER_STOP_REBALANCE.0 == 28);
    assert!(HANDLER_LOAD_REBALANCE_META.0 == 29);
    assert!(HANDLER_LOAD_TRANSITION_TIER_CONFIG.0 == 30);
    assert!(HANDLER_DELETE_POLICY.0 == 31);
    assert!(HANDLER_LOAD_POLICY.0 == 32);
    assert!(HANDLER_LOAD_POLICY_MAPPING.0 == 33);
    assert!(HANDLER_DELETE_SERVICE_ACCOUNT.0 == 34);
    assert!(HANDLER_LOAD_SERVICE_ACCOUNT.0 == 35);
    assert!(HANDLER_DELETE_USER.0 == 36);
    assert!(HANDLER_LOAD_USER.0 == 37);
    assert!(HANDLER_LOAD_GROUP.0 == 38);
    assert!(HANDLER_HEAL_BUCKET.0 == 39);
    assert!(HANDLER_MAKE_BUCKET.0 == 40);
    assert!(HANDLER_HEAD_BUCKET.0 == 41);
    assert!(HANDLER_DELETE_BUCKET.0 == 42);
    assert!(HANDLER_GET_METRICS.0 == 43);
    assert!(HANDLER_GET_RESOURCE_METRICS.0 == 44);
    assert!(HANDLER_GET_MEM_INFO.0 == 45);
    assert!(HANDLER_GET_PROC_INFO.0 == 46);
    assert!(HANDLER_GET_OS_INFO.0 == 47);
    assert!(HANDLER_GET_PARTITIONS.0 == 48);
    assert!(HANDLER_GET_NET_INFO.0 == 49);
    assert!(HANDLER_GET_CP_US.0 == 50);
    assert!(HANDLER_SERVER_INFO.0 == 51);
    assert!(HANDLER_GET_SYS_CONFIG.0 == 52);
    assert!(HANDLER_GET_SYS_SERVICES.0 == 53);
    assert!(HANDLER_GET_SYS_ERRORS.0 == 54);
    assert!(HANDLER_GET_ALL_BUCKET_STATS.0 == 55);
    assert!(HANDLER_GET_BUCKET_STATS.0 == 56);
    assert!(HANDLER_GET_SR_METRICS.0 == 57);
    assert!(HANDLER_GET_PEER_METRICS.0 == 58);
    assert!(HANDLER_GET_METACACHE_LISTING.0 == 59);
    assert!(HANDLER_UPDATE_METACACHE_LISTING.0 == 60);
    assert!(HANDLER_GET_PEER_BUCKET_METRICS.0 == 61);
    assert!(HANDLER_STORAGE_INFO.0 == 62);
    assert!(HANDLER_CONSOLE_LOG.0 == 63);
    assert!(HANDLER_LIST_DIR.0 == 64);
    assert!(HANDLER_GET_LOCKS.0 == 65);
    assert!(HANDLER_BACKGROUND_HEAL_STATUS.0 == 66);
    assert!(HANDLER_GET_LAST_DAY_TIER_STATS.0 == 67);
    assert!(HANDLER_SIGNAL_SERVICE.0 == 68);
    assert!(HANDLER_GET_BANDWIDTH.0 == 69);
    assert!(HANDLER_WRITE_ALL.0 == 70);
    assert!(HANDLER_LIST_BUCKETS.0 == 71);
    assert!(HANDLER_RENAME_DATA_INLINE.0 == 72);
    assert!(HANDLER_RENAME_DATA2.0 == 73);
    assert!(HANDLER_CHECK_PARTS2.0 == 74);
    assert!(HANDLER_RENAME_PART.0 == 75);
    assert!(HANDLER_CLEAR_UPLOAD_ID.0 == 76);
    assert!(HANDLER_CHECK_PARTS3.0 == 77);
    assert!(HANDLER_RESTORE_CAPABILITY.0 == 78);
    assert!(HANDLER_TEST.0 == 79);
    assert!(HANDLER_TEST2.0 == 80);
    assert!(HANDLER_LAST.0 == 81);
};

pub(crate) const _HANDLER_ID_NAME: &str = "handlerInvalidLockLockLockRLockLockUnlockLockRUnlockLockRefreshLockForceUnlockWalkDirStatVolDiskInfoNSScannerReadXLReadVersionDeleteFileDeleteVersionUpdateMetadataWriteMetadataCheckPartsRenameDataRenameFileReadAllServerVerifyTraceListenDeleteBucketMetadataLoadBucketMetadataReloadSiteReplicationConfigReloadPoolMetaStopRebalanceLoadRebalanceMetaLoadTransitionTierConfigDeletePolicyLoadPolicyLoadPolicyMappingDeleteServiceAccountLoadServiceAccountDeleteUserLoadUserLoadGroupHealBucketMakeBucketHeadBucketDeleteBucketGetMetricsGetResourceMetricsGetMemInfoGetProcInfoGetOSInfoGetPartitionsGetNetInfoGetCPUsServerInfoGetSysConfigGetSysServicesGetSysErrorsGetAllBucketStatsGetBucketStatsGetSRMetricsGetPeerMetricsGetMetacacheListingUpdateMetacacheListingGetPeerBucketMetricsStorageInfoConsoleLogListDirGetLocksBackgroundHealStatusGetLastDayTierStatsSignalServiceGetBandwidthWriteAllListBucketsRenameDataInlineRenameData2CheckParts2RenamePartClearUploadIDCheckParts3RestoreCapabilityhandlerTesthandlerTest2handlerLast";

pub(crate) static _HANDLER_ID_INDEX: [u16; 83] = [0, 14, 22, 31, 41, 52, 63, 78, 85, 92, 100, 109, 115, 126, 136, 149, 163, 176, 186, 196, 206, 213, 225, 230, 236, 256, 274, 301, 315, 328, 345, 369, 381, 391, 408, 428, 446, 456, 464, 473, 483, 493, 503, 515, 525, 543, 553, 564, 573, 586, 596, 603, 613, 625, 639, 651, 668, 682, 694, 708, 727, 749, 769, 780, 790, 797, 805, 825, 844, 857, 869, 877, 888, 904, 915, 926, 936, 949, 960, 977, 988, 1000, 1011];

impl HandlerID {
    pub fn string(&self) -> String {
        let i = self.0;
        let index = (i as i64) - 0;
        if index as usize >= _HANDLER_ID_INDEX.len() - 1 {
            return format!("{}{}{}", "HandlerID(", i as i64, ")");
        }
        _HANDLER_ID_NAME[_HANDLER_ID_INDEX[index as usize] as usize.._HANDLER_ID_INDEX[index as usize + 1] as usize].to_string()
    }
}

impl std::fmt::Display for HandlerID {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.string())
    }
}
