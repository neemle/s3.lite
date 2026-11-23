// Name tables of the Go policy package (v3.16.1), kept as plain source; tests/it/go_diff.rs compares them with the
// tables the Go program dumps (tests/fixtures/go_policy).
use crate::domain::policy::Action;
use crate::domain::policy::AdminAction;
use base64::Engine as _;
use std::fmt::Write as _;
// ---- S3 actions
pub const ABORT_MULTIPART_UPLOAD_ACTION: Action = Action("s3:AbortMultipartUpload");
pub const CREATE_BUCKET_ACTION: Action = Action("s3:CreateBucket");
pub const DELETE_BUCKET_ACTION: Action = Action("s3:DeleteBucket");
pub const DELETE_BUCKET_POLICY_ACTION: Action = Action("s3:DeleteBucketPolicy");
pub const DELETE_BUCKET_CORS_ACTION: Action = Action("s3:DeleteBucketCors");
pub const DELETE_OBJECT_ACTION: Action = Action("s3:DeleteObject");
pub const GET_BUCKET_LOCATION_ACTION: Action = Action("s3:GetBucketLocation");
pub const GET_BUCKET_NOTIFICATION_ACTION: Action = Action("s3:GetBucketNotification");
pub const GET_BUCKET_POLICY_ACTION: Action = Action("s3:GetBucketPolicy");
pub const GET_BUCKET_CORS_ACTION: Action = Action("s3:GetBucketCors");
pub const GET_OBJECT_ACTION: Action = Action("s3:GetObject");
pub const GET_OBJECT_ATTRIBUTES_ACTION: Action = Action("s3:GetObjectAttributes");
pub const HEAD_BUCKET_ACTION: Action = Action("s3:HeadBucket");
pub const LIST_ALL_MY_BUCKETS_ACTION: Action = Action("s3:ListAllMyBuckets");
pub const LIST_BUCKET_ACTION: Action = Action("s3:ListBucket");
pub const GET_BUCKET_POLICY_STATUS_ACTION: Action = Action("s3:GetBucketPolicyStatus");
pub const LIST_BUCKET_VERSIONS_ACTION: Action = Action("s3:ListBucketVersions");
pub const LIST_BUCKET_MULTIPART_UPLOADS_ACTION: Action = Action("s3:ListBucketMultipartUploads");
pub const LIST_MULTIPART_UPLOAD_PARTS_ACTION: Action = Action("s3:ListMultipartUploadParts");
pub const PUT_BUCKET_LIFECYCLE_ACTION: Action = Action("s3:PutLifecycleConfiguration");
pub const GET_BUCKET_LIFECYCLE_ACTION: Action = Action("s3:GetLifecycleConfiguration");
pub const PUT_BUCKET_NOTIFICATION_ACTION: Action = Action("s3:PutBucketNotification");
pub const PUT_BUCKET_POLICY_ACTION: Action = Action("s3:PutBucketPolicy");
pub const PUT_BUCKET_CORS_ACTION: Action = Action("s3:PutBucketCors");
pub const PUT_OBJECT_ACTION: Action = Action("s3:PutObject");
pub const DELETE_OBJECT_VERSION_ACTION: Action = Action("s3:DeleteObjectVersion");
pub const DELETE_OBJECT_VERSION_TAGGING_ACTION: Action = Action("s3:DeleteObjectVersionTagging");
pub const GET_OBJECT_VERSION_ACTION: Action = Action("s3:GetObjectVersion");
pub const GET_OBJECT_VERSION_ATTRIBUTES_ACTION: Action = Action("s3:GetObjectVersionAttributes");
pub const GET_OBJECT_VERSION_TAGGING_ACTION: Action = Action("s3:GetObjectVersionTagging");
pub const PUT_OBJECT_VERSION_TAGGING_ACTION: Action = Action("s3:PutObjectVersionTagging");
pub const BYPASS_GOVERNANCE_RETENTION_ACTION: Action = Action("s3:BypassGovernanceRetention");
pub const PUT_OBJECT_RETENTION_ACTION: Action = Action("s3:PutObjectRetention");
pub const GET_OBJECT_RETENTION_ACTION: Action = Action("s3:GetObjectRetention");
pub const GET_OBJECT_LEGAL_HOLD_ACTION: Action = Action("s3:GetObjectLegalHold");
pub const PUT_OBJECT_LEGAL_HOLD_ACTION: Action = Action("s3:PutObjectLegalHold");
pub const GET_BUCKET_OBJECT_LOCK_CONFIGURATION_ACTION: Action = Action("s3:GetBucketObjectLockConfiguration");
pub const PUT_BUCKET_OBJECT_LOCK_CONFIGURATION_ACTION: Action = Action("s3:PutBucketObjectLockConfiguration");
pub const GET_BUCKET_TAGGING_ACTION: Action = Action("s3:GetBucketTagging");
pub const PUT_BUCKET_TAGGING_ACTION: Action = Action("s3:PutBucketTagging");
pub const GET_OBJECT_TAGGING_ACTION: Action = Action("s3:GetObjectTagging");
pub const PUT_OBJECT_TAGGING_ACTION: Action = Action("s3:PutObjectTagging");
pub const DELETE_OBJECT_TAGGING_ACTION: Action = Action("s3:DeleteObjectTagging");
pub const PUT_BUCKET_ENCRYPTION_ACTION: Action = Action("s3:PutEncryptionConfiguration");
pub const GET_BUCKET_ENCRYPTION_ACTION: Action = Action("s3:GetEncryptionConfiguration");
pub const PUT_BUCKET_VERSIONING_ACTION: Action = Action("s3:PutBucketVersioning");
pub const GET_BUCKET_VERSIONING_ACTION: Action = Action("s3:GetBucketVersioning");
pub const GET_REPLICATION_CONFIGURATION_ACTION: Action = Action("s3:GetReplicationConfiguration");
pub const PUT_REPLICATION_CONFIGURATION_ACTION: Action = Action("s3:PutReplicationConfiguration");
pub const REPLICATE_OBJECT_ACTION: Action = Action("s3:ReplicateObject");
pub const REPLICATE_DELETE_ACTION: Action = Action("s3:ReplicateDelete");
pub const REPLICATE_TAGS_ACTION: Action = Action("s3:ReplicateTags");
pub const RESTORE_OBJECT_ACTION: Action = Action("s3:RestoreObject");
pub const RESET_BUCKET_REPLICATION_STATE_ACTION: Action = Action("s3:ResetBucketReplicationState");
pub const ALL_ACTIONS: Action = Action("s3:*");
// ---- admin actions
pub const HEAL_ADMIN_ACTION: AdminAction = AdminAction("admin:Heal");
pub const DECOMMISSION_ADMIN_ACTION: AdminAction = AdminAction("admin:Decommission");
pub const REBALANCE_ADMIN_ACTION: AdminAction = AdminAction("admin:Rebalance");
pub const STORAGE_INFO_ADMIN_ACTION: AdminAction = AdminAction("admin:StorageInfo");
pub const PROMETHEUS_ADMIN_ACTION: AdminAction = AdminAction("admin:Prometheus");
pub const DATA_USAGE_INFO_ADMIN_ACTION: AdminAction = AdminAction("admin:DataUsageInfo");
pub const FORCE_UNLOCK_ADMIN_ACTION: AdminAction = AdminAction("admin:ForceUnlock");
pub const TOP_LOCKS_ADMIN_ACTION: AdminAction = AdminAction("admin:TopLocksInfo");
pub(crate) const PROFILING_ADMIN_ACTION: AdminAction = AdminAction("admin:Profiling");
pub const TRACE_ADMIN_ACTION: AdminAction = AdminAction("admin:ServerTrace");
pub const CONSOLE_LOG_ADMIN_ACTION: AdminAction = AdminAction("admin:ConsoleLog");
pub const SERVER_INFO_ADMIN_ACTION: AdminAction = AdminAction("admin:ServerInfo");
pub const HEALTH_INFO_ADMIN_ACTION: AdminAction = AdminAction("admin:OBDInfo");
pub(crate) const LICENSE_INFO_ADMIN_ACTION: AdminAction = AdminAction("admin:LicenseInfo");
pub(crate) const BANDWIDTH_MONITOR_ACTION: AdminAction = AdminAction("admin:BandwidthMonitor");
pub const SERVER_UPDATE_ADMIN_ACTION: AdminAction = AdminAction("admin:ServerUpdate");
pub const SERVICE_RESTART_ADMIN_ACTION: AdminAction = AdminAction("admin:ServiceRestart");
pub const SERVICE_STOP_ADMIN_ACTION: AdminAction = AdminAction("admin:ServiceStop");
pub const SERVICE_FREEZE_ADMIN_ACTION: AdminAction = AdminAction("admin:ServiceFreeze");
pub(crate) const SERVICE_CORDON_ADMIN_ACTION: AdminAction = AdminAction("admin:ServiceCordon");
pub const CONFIG_UPDATE_ADMIN_ACTION: AdminAction = AdminAction("admin:ConfigUpdate");
pub const CREATE_USER_ADMIN_ACTION: AdminAction = AdminAction("admin:CreateUser");
pub const DELETE_USER_ADMIN_ACTION: AdminAction = AdminAction("admin:DeleteUser");
pub const LIST_USERS_ADMIN_ACTION: AdminAction = AdminAction("admin:ListUsers");
pub const ENABLE_USER_ADMIN_ACTION: AdminAction = AdminAction("admin:EnableUser");
pub const DISABLE_USER_ADMIN_ACTION: AdminAction = AdminAction("admin:DisableUser");
pub const GET_USER_ADMIN_ACTION: AdminAction = AdminAction("admin:GetUser");
pub const CHANGE_MY_PASSWORD_ADMIN_ACTION: AdminAction = AdminAction("admin:ChangeMyPassword");
pub const SITE_REPLICATION_ADD_ACTION: AdminAction = AdminAction("admin:SiteReplicationAdd");
pub const SITE_REPLICATION_REMOVE_ACTION: AdminAction = AdminAction("admin:SiteReplicationRemove");
pub const SITE_REPLICATION_RESYNC_ACTION: AdminAction = AdminAction("admin:SiteReplicationResync");
pub const SITE_REPLICATION_INFO_ACTION: AdminAction = AdminAction("admin:SiteReplicationInfo");
pub const SITE_REPLICATION_OPERATION_ACTION: AdminAction = AdminAction("admin:SiteReplicationOperation");
pub const CREATE_SERVICE_ACCOUNT_ADMIN_ACTION: AdminAction = AdminAction("admin:CreateServiceAccount");
pub const UPDATE_SERVICE_ACCOUNT_ADMIN_ACTION: AdminAction = AdminAction("admin:UpdateServiceAccount");
pub const REMOVE_SERVICE_ACCOUNT_ADMIN_ACTION: AdminAction = AdminAction("admin:RemoveServiceAccount");
pub const LIST_SERVICE_ACCOUNTS_ADMIN_ACTION: AdminAction = AdminAction("admin:ListServiceAccounts");
pub const LIST_TEMPORARY_ACCOUNTS_ADMIN_ACTION: AdminAction = AdminAction("admin:ListTemporaryAccounts");
pub const ADD_USER_TO_GROUP_ADMIN_ACTION: AdminAction = AdminAction("admin:AddUserToGroup");
pub(crate) const REMOVE_USER_FROM_GROUP_ADMIN_ACTION: AdminAction = AdminAction("admin:RemoveUserFromGroup");
pub const GET_GROUP_ADMIN_ACTION: AdminAction = AdminAction("admin:GetGroup");
pub const LIST_GROUPS_ADMIN_ACTION: AdminAction = AdminAction("admin:ListGroups");
pub const ENABLE_GROUP_ADMIN_ACTION: AdminAction = AdminAction("admin:EnableGroup");
pub const DISABLE_GROUP_ADMIN_ACTION: AdminAction = AdminAction("admin:DisableGroup");
pub const CREATE_POLICY_ADMIN_ACTION: AdminAction = AdminAction("admin:CreatePolicy");
pub const DELETE_POLICY_ADMIN_ACTION: AdminAction = AdminAction("admin:DeletePolicy");
pub const GET_POLICY_ADMIN_ACTION: AdminAction = AdminAction("admin:GetPolicy");
pub const ATTACH_POLICY_ADMIN_ACTION: AdminAction = AdminAction("admin:AttachUserOrGroupPolicy");
pub const UPDATE_POLICY_ASSOCIATION_ACTION: AdminAction = AdminAction("admin:UpdatePolicyAssociation");
pub const LIST_USER_POLICIES_ADMIN_ACTION: AdminAction = AdminAction("admin:ListUserPolicies");
pub const SET_BUCKET_QUOTA_ADMIN_ACTION: AdminAction = AdminAction("admin:SetBucketQuota");
pub const GET_BUCKET_QUOTA_ADMIN_ACTION: AdminAction = AdminAction("admin:GetBucketQuota");
pub const SET_BUCKET_TARGET_ACTION: AdminAction = AdminAction("admin:SetBucketTarget");
pub const GET_BUCKET_TARGET_ACTION: AdminAction = AdminAction("admin:GetBucketTarget");
pub const REPLICATION_DIFF: AdminAction = AdminAction("admin:ReplicationDiff");
pub const IMPORT_BUCKET_METADATA_ACTION: AdminAction = AdminAction("admin:ImportBucketMetadata");
pub const EXPORT_BUCKET_METADATA_ACTION: AdminAction = AdminAction("admin:ExportBucketMetadata");
pub const SET_TIER_ACTION: AdminAction = AdminAction("admin:SetTier");
pub const LIST_TIER_ACTION: AdminAction = AdminAction("admin:ListTier");
pub const EXPORT_IAM_ACTION: AdminAction = AdminAction("admin:ExportIAM");
pub const IMPORT_IAM_ACTION: AdminAction = AdminAction("admin:ImportIAM");
pub const LIST_BATCH_JOBS_ACTION: AdminAction = AdminAction("admin:ListBatchJobs");
pub const DESCRIBE_BATCH_JOB_ACTION: AdminAction = AdminAction("admin:DescribeBatchJob");
pub const START_BATCH_JOB_ACTION: AdminAction = AdminAction("admin:StartBatchJob");
pub const CANCEL_BATCH_JOB_ACTION: AdminAction = AdminAction("admin:CancelBatchJob");
pub(crate) const GENERATE_BATCH_JOB_ACTION: AdminAction = AdminAction("admin:GenerateBatchJob");
pub(crate) const INVENTORY_CONTROL_ACTION: AdminAction = AdminAction("admin:InventoryControl");
pub(crate) const CLUSTER_INFO_ACTION: AdminAction = AdminAction("admin:ClusterInfo");
pub(crate) const POOL_LIST_ACTION: AdminAction = AdminAction("admin:PoolList");
pub(crate) const POOL_INFO_ACTION: AdminAction = AdminAction("admin:PoolInfo");
pub(crate) const NODE_LIST_ACTION: AdminAction = AdminAction("admin:NodeList");
pub(crate) const NODE_INFO_ACTION: AdminAction = AdminAction("admin:NodeInfo");
pub(crate) const SET_INFO_ACTION: AdminAction = AdminAction("admin:SetInfo");
pub(crate) const DRIVE_LIST_ACTION: AdminAction = AdminAction("admin:DriveList");
pub(crate) const DRIVE_INFO_ACTION: AdminAction = AdminAction("admin:DriveInfo");
pub const ALL_ADMIN_ACTIONS: AdminAction = AdminAction("admin:*");
// ---- KMS actions (KMSAction is an alias of AdminAction)
pub const KMS_CREATE_KEY_ACTION: AdminAction = AdminAction("kms:CreateKey");
pub const KMS_LIST_KEYS_ACTION: AdminAction = AdminAction("kms:ListKeys");
pub const KMS_KEY_STATUS_ACTION: AdminAction = AdminAction("kms:KeyStatus");
pub const KMS_STATUS_ACTION: AdminAction = AdminAction("kms:Status");
pub const KMSAPI_ACTION: AdminAction = AdminAction("kms:API");
pub const KMS_METRICS_ACTION: AdminAction = AdminAction("kms:Metrics");
pub const KMS_VERSION_ACTION: AdminAction = AdminAction("kms:Version");
pub(crate) const ALL_KMS_ACTIONS: AdminAction = AdminAction("kms:*");
// ---- STS actions
pub const ASSUME_ROLE_WITH_WEB_IDENTITY_ACTION: Action = Action("sts:AssumeRoleWithWebIdentity");
pub(crate) const S3_TABLES_CREATE_TABLE_ACTION: Action = Action("s3tables:CreateTable");
pub(crate) const S3_TABLES_GET_NAMESPACE_ACTION: Action = Action("s3tables:GetNamespace");
pub(crate) const S3_TABLES_GET_TABLE_ACTION: Action = Action("s3tables:GetTable");
pub(crate) const S3_TABLES_GET_TABLE_DATA_ACTION: Action = Action("s3tables:GetTableData");
pub(crate) const S3_TABLES_GET_TABLE_ENCRYPTION_ACTION: Action = Action("s3tables:GetTableEncryption");
pub(crate) const S3_TABLES_GET_TABLE_MAINTENANCE_CONFIGURATION_ACTION: Action = Action("s3tables:GetTableMaintenanceConfiguration");
pub(crate) const S3_TABLES_GET_TABLE_MAINTENANCE_JOB_STATUS_ACTION: Action = Action("s3tables:GetTableMaintenanceJobStatus");
pub(crate) const S3_TABLES_GET_TABLE_METADATA_LOCATION_ACTION: Action = Action("s3tables:GetTableMetadataLocation");
pub(crate) const S3_TABLES_GET_TABLE_POLICY_ACTION: Action = Action("s3tables:GetTablePolicy");
pub(crate) const S3_TABLES_LIST_NAMESPACES_ACTION: Action = Action("s3tables:ListNamespaces");
pub(crate) const S3_TABLES_LIST_TABLES_ACTION: Action = Action("s3tables:ListTables");
pub(crate) const S3_TABLES_PUT_TABLE_DATA_ACTION: Action = Action("s3tables:PutTableData");
pub(crate) const S3_TABLES_REGISTER_TABLE_ACTION: Action = Action("s3tables:RegisterTable");
pub(crate) const S3_TABLES_RENAME_TABLE_ACTION: Action = Action("s3tables:RenameTable");
pub(crate) const S3_TABLES_UPDATE_TABLE_METADATA_LOCATION_ACTION: Action = Action("s3tables:UpdateTableMetadataLocation");
pub(crate) const S3_TABLES_GET_WAREHOUSE_ACTION: Action = Action("s3tables:GetWarehouse");
pub(crate) const S3_TABLES_GET_WAREHOUSE_ENCRYPTION_ACTION: Action = Action("s3tables:GetWarehouseEncryption");
pub(crate) const S3_TABLES_GET_WAREHOUSE_MAINTENANCE_CONFIGURATION_ACTION: Action = Action("s3tables:GetWarehouseMaintenanceConfiguration");
pub(crate) const S3_TABLES_GET_WAREHOUSE_POLICY_ACTION: Action = Action("s3tables:GetWarehousePolicy");
pub(crate) const S3_TABLES_LIST_WAREHOUSES_ACTION: Action = Action("s3tables:ListWarehouses");
pub(crate) const S3_TABLES_GET_CONFIG_ACTION: Action = Action("s3tables:GetConfig");
pub(crate) const S3_TABLES_TABLE_METRICS_ACTION: Action = Action("s3tables:TableMetrics");
pub(crate) const S3_TABLES_UPDATE_TABLE_ACTION: Action = Action("s3tables:UpdateTable");
pub(crate) const S3_TABLES_CREATE_VIEW_ACTION: Action = Action("s3tables:CreateView");
pub(crate) const S3_TABLES_DELETE_VIEW_ACTION: Action = Action("s3tables:DeleteView");
pub(crate) const S3_TABLES_GET_VIEW_ACTION: Action = Action("s3tables:GetView");
pub(crate) const S3_TABLES_RENAME_VIEW_ACTION: Action = Action("s3tables:RenameView");
pub(crate) const S3_TABLES_UPDATE_VIEW_ACTION: Action = Action("s3tables:UpdateView");
pub(crate) const S3_TABLES_LIST_VIEWS_ACTION: Action = Action("s3tables:ListViews");
pub(crate) const S3_TABLES_REGISTER_VIEW_ACTION: Action = Action("s3tables:RegisterView");
pub(crate) const S3_TABLES_UPDATE_NAMESPACE_PROPERTIES_ACTION: Action = Action("s3tables:UpdateNamespaceProperties");
pub const ALL_S3_TABLES_ACTIONS: Action = Action("s3tables:*");

pub static SUPPORTED_ACTIONS: &[&str] = &[
    "s3:*",
    "s3:AbortMultipartUpload",
    "s3:BypassGovernanceRetention",
    "s3:CreateBucket",
    "s3:DeleteBucket",
    "s3:DeleteBucketCors",
    "s3:DeleteBucketPolicy",
    "s3:DeleteObject",
    "s3:DeleteObjectTagging",
    "s3:DeleteObjectVersion",
    "s3:DeleteObjectVersionTagging",
    "s3:ForceDeleteBucket",
    "s3:GetBucketCors",
    "s3:GetBucketLocation",
    "s3:GetBucketNotification",
    "s3:GetBucketObjectLockConfiguration",
    "s3:GetBucketPolicy",
    "s3:GetBucketPolicyStatus",
    "s3:GetBucketQOS",
    "s3:GetBucketTagging",
    "s3:GetBucketVersioning",
    "s3:GetEncryptionConfiguration",
    "s3:GetInventoryConfiguration",
    "s3:GetLifecycleConfiguration",
    "s3:GetObject",
    "s3:GetObjectAttributes",
    "s3:GetObjectLegalHold",
    "s3:GetObjectRetention",
    "s3:GetObjectTagging",
    "s3:GetObjectVersion",
    "s3:GetObjectVersionAttributes",
    "s3:GetObjectVersionForReplication",
    "s3:GetObjectVersionTagging",
    "s3:GetReplicationConfiguration",
    "s3:HeadBucket",
    "s3:ListAllMyBuckets",
    "s3:ListBucket",
    "s3:ListBucketMultipartUploads",
    "s3:ListBucketVersions",
    "s3:ListMultipartUploadParts",
    "s3:ListenBucketNotification",
    "s3:ListenNotification",
    "s3:PutBucketCors",
    "s3:PutBucketNotification",
    "s3:PutBucketObjectLockConfiguration",
    "s3:PutBucketPolicy",
    "s3:PutBucketQOS",
    "s3:PutBucketTagging",
    "s3:PutBucketVersioning",
    "s3:PutEncryptionConfiguration",
    "s3:PutInventoryConfiguration",
    "s3:PutLifecycleConfiguration",
    "s3:PutObject",
    "s3:PutObjectFanOut",
    "s3:PutObjectLegalHold",
    "s3:PutObjectRetention",
    "s3:PutObjectTagging",
    "s3:PutObjectVersionTagging",
    "s3:PutReplicationConfiguration",
    "s3:ReplicateDelete",
    "s3:ReplicateObject",
    "s3:ReplicateTags",
    "s3:ResetBucketReplicationState",
    "s3:RestoreObject",
    "s3:UpdateObjectEncryption",
    "s3express:CreateSession",
];

pub static SUPPORTED_OBJECT_ACTIONS: &[&str] = &[
    "s3:*",
    "s3:AbortMultipartUpload",
    "s3:BypassGovernanceRetention",
    "s3:DeleteObject",
    "s3:DeleteObjectTagging",
    "s3:DeleteObjectVersion",
    "s3:DeleteObjectVersionTagging",
    "s3:GetObject",
    "s3:GetObjectAttributes",
    "s3:GetObjectLegalHold",
    "s3:GetObjectRetention",
    "s3:GetObjectTagging",
    "s3:GetObjectVersion",
    "s3:GetObjectVersionAttributes",
    "s3:GetObjectVersionForReplication",
    "s3:GetObjectVersionTagging",
    "s3:ListMultipartUploadParts",
    "s3:PutObject",
    "s3:PutObjectFanOut",
    "s3:PutObjectLegalHold",
    "s3:PutObjectRetention",
    "s3:PutObjectTagging",
    "s3:PutObjectVersionTagging",
    "s3:ReplicateDelete",
    "s3:ReplicateObject",
    "s3:ReplicateTags",
    "s3:ResetBucketReplicationState",
    "s3:RestoreObject",
    "s3:UpdateObjectEncryption",
];

pub static SUPPORTED_ADMIN_ACTIONS: &[&str] = &[
    "admin:*",
    "admin:AddUserToGroup",
    "admin:AttachUserOrGroupPolicy",
    "admin:BandwidthMonitor",
    "admin:CancelBatchJob",
    "admin:ChangeMyPassword",
    "admin:ClusterInfo",
    "admin:ConfigUpdate",
    "admin:ConsoleLog",
    "admin:CreatePolicy",
    "admin:CreateServiceAccount",
    "admin:CreateUser",
    "admin:DataUsageInfo",
    "admin:Decommission",
    "admin:DeletePolicy",
    "admin:DeleteUser",
    "admin:DeltaSharing",
    "admin:DeltaSharingCreateShare",
    "admin:DeltaSharingCreateToken",
    "admin:DeltaSharingDeleteShare",
    "admin:DeltaSharingDeleteToken",
    "admin:DeltaSharingGetShare",
    "admin:DeltaSharingListShares",
    "admin:DeltaSharingListTokens",
    "admin:DeltaSharingUpdateShare",
    "admin:DescribeBatchJob",
    "admin:DisableGroup",
    "admin:DisableUser",
    "admin:DriveInfo",
    "admin:DriveList",
    "admin:EnableGroup",
    "admin:EnableUser",
    "admin:ExportBucketMetadata",
    "admin:ExportIAM",
    "admin:ForceUnlock",
    "admin:GenerateBatchJob",
    "admin:GetBucketQuota",
    "admin:GetBucketTarget",
    "admin:GetGroup",
    "admin:GetPolicy",
    "admin:GetUser",
    "admin:Heal",
    "admin:ImportBucketMetadata",
    "admin:ImportIAM",
    "admin:InspectData",
    "admin:InventoryControl",
    "admin:KMSCreateKey",
    "admin:KMSKeyStatus",
    "admin:LicenseInfo",
    "admin:ListBatchJobs",
    "admin:ListGroups",
    "admin:ListServiceAccounts",
    "admin:ListTemporaryAccounts",
    "admin:ListTier",
    "admin:ListUserPolicies",
    "admin:ListUsers",
    "admin:NodeInfo",
    "admin:NodeList",
    "admin:OBDInfo",
    "admin:PoolInfo",
    "admin:PoolList",
    "admin:Profiling",
    "admin:Prometheus",
    "admin:ReadAPILogs",
    "admin:ReadAlerts",
    "admin:ReadAuditLogs",
    "admin:ReadErrorLogs",
    "admin:Rebalance",
    "admin:RemoveServiceAccount",
    "admin:RemoveUserFromGroup",
    "admin:ReplicationDiff",
    "admin:ServerInfo",
    "admin:ServerTrace",
    "admin:ServerUpdate",
    "admin:ServiceCordon",
    "admin:ServiceFreeze",
    "admin:ServiceRestart",
    "admin:ServiceStop",
    "admin:SetBucketQuota",
    "admin:SetBucketTarget",
    "admin:SetInfo",
    "admin:SetTier",
    "admin:SiteReplicationAdd",
    "admin:SiteReplicationDisable",
    "admin:SiteReplicationInfo",
    "admin:SiteReplicationOperation",
    "admin:SiteReplicationRemove",
    "admin:SiteReplicationResync",
    "admin:StartBatchJob",
    "admin:StorageInfo",
    "admin:TablesReplicationAdd",
    "admin:TablesReplicationInfo",
    "admin:TablesReplicationRemove",
    "admin:TopLocksInfo",
    "admin:UpdatePolicyAssociation",
    "admin:UpdateServiceAccount",
];

pub static ADMIN_ACTIONS_WITH_RESOURCE: &[&str] = &[
    "admin:ExportBucketMetadata",
    "admin:GetBucketQuota",
    "admin:GetBucketTarget",
    "admin:Heal",
    "admin:ImportBucketMetadata",
    "admin:InventoryControl",
    "admin:ReplicationDiff",
    "admin:SetBucketQuota",
    "admin:SetBucketTarget",
];

pub static SUPPORTED_TABLE_ACTIONS: &[&str] = &[
    "s3tables:*",
    "s3tables:CreateNamespace",
    "s3tables:CreateTable",
    "s3tables:CreateTableBucket",
    "s3tables:CreateView",
    "s3tables:CreateWarehouse",
    "s3tables:DeleteNamespace",
    "s3tables:DeleteTable",
    "s3tables:DeleteTableBucket",
    "s3tables:DeleteTableBucketEncryption",
    "s3tables:DeleteTableBucketPolicy",
    "s3tables:DeleteTablePolicy",
    "s3tables:DeleteView",
    "s3tables:DeleteWarehouse",
    "s3tables:DeleteWarehouseEncryption",
    "s3tables:DeleteWarehousePolicy",
    "s3tables:GetConfig",
    "s3tables:GetNamespace",
    "s3tables:GetTable",
    "s3tables:GetTableBucket",
    "s3tables:GetTableBucketEncryption",
    "s3tables:GetTableBucketMaintenanceConfiguration",
    "s3tables:GetTableBucketPolicy",
    "s3tables:GetTableData",
    "s3tables:GetTableEncryption",
    "s3tables:GetTableMaintenanceConfiguration",
    "s3tables:GetTableMaintenanceJobStatus",
    "s3tables:GetTableMetadataLocation",
    "s3tables:GetTablePolicy",
    "s3tables:GetView",
    "s3tables:GetWarehouse",
    "s3tables:GetWarehouseEncryption",
    "s3tables:GetWarehouseMaintenanceConfiguration",
    "s3tables:GetWarehousePolicy",
    "s3tables:ListNamespaces",
    "s3tables:ListTableBuckets",
    "s3tables:ListTables",
    "s3tables:ListTagsForResource",
    "s3tables:ListViews",
    "s3tables:ListWarehouses",
    "s3tables:PutTableBucketEncryption",
    "s3tables:PutTableBucketMaintenanceConfiguration",
    "s3tables:PutTableBucketPolicy",
    "s3tables:PutTableData",
    "s3tables:PutTableEncryption",
    "s3tables:PutTableMaintenanceConfiguration",
    "s3tables:PutTablePolicy",
    "s3tables:PutWarehouseEncryption",
    "s3tables:PutWarehouseMaintenanceConfiguration",
    "s3tables:PutWarehousePolicy",
    "s3tables:RegisterTable",
    "s3tables:RegisterView",
    "s3tables:RenameTable",
    "s3tables:RenameView",
    "s3tables:TableMetrics",
    "s3tables:TagResource",
    "s3tables:UntagResource",
    "s3tables:UpdateNamespaceProperties",
    "s3tables:UpdateTable",
    "s3tables:UpdateTableMetadataLocation",
    "s3tables:UpdateView",
];

pub static SUPPORTED_VECTORS_ACTIONS: &[&str] = &[
    "s3vectors:*",
    "s3vectors:CreateIndex",
    "s3vectors:CreateVectorBucket",
    "s3vectors:DeleteIndex",
    "s3vectors:DeleteVectorBucket",
    "s3vectors:DeleteVectors",
    "s3vectors:GetIndex",
    "s3vectors:GetVectorBucket",
    "s3vectors:GetVectors",
    "s3vectors:ListIndexes",
    "s3vectors:ListVectorBuckets",
    "s3vectors:ListVectors",
    "s3vectors:PutVectors",
    "s3vectors:QueryVectors",
];

pub static SUPPORTED_KMS_ACTIONS: &[&str] = &[
    "kms:*",
    "kms:API",
    "kms:AssignPolicy",
    "kms:AuditLog",
    "kms:CreateKey",
    "kms:DeleteIdentity",
    "kms:DeleteKey",
    "kms:DeletePolicy",
    "kms:DescribeIdentity",
    "kms:DescribePolicy",
    "kms:DescribeSelfIdentity",
    "kms:ErrorLog",
    "kms:GetPolicy",
    "kms:ImportKey",
    "kms:KeyStatus",
    "kms:ListIdentities",
    "kms:ListKeys",
    "kms:ListPolicies",
    "kms:Metrics",
    "kms:SetPolicy",
    "kms:Status",
    "kms:Version",
];

pub static SUPPORTED_STS_ACTIONS: &[&str] = &[
    "sts:*",
    "sts:AssumeRole",
    "sts:AssumeRoleLDAPIdentity",
    "sts:AssumeRoleWithClientCertificate",
    "sts:AssumeRoleWithClientGrants",
    "sts:AssumeRoleWithCustomToken",
    "sts:AssumeRoleWithWebIdentity",
];

pub(super) static SENSITIVE_BUCKET_MUTATION_ACTIONS: &[&str] = &[
    "s3:DeleteBucket",
    "s3:DeleteBucketCors",
    "s3:DeleteBucketPolicy",
    "s3:ForceDeleteBucket",
    "s3:PutBucketCors",
    "s3:PutBucketObjectLockConfiguration",
    "s3:PutBucketPolicy",
    "s3:PutBucketQOS",
    "s3:PutBucketVersioning",
    "s3:PutInventoryConfiguration",
    "s3:PutLifecycleConfiguration",
    "s3:PutReplicationConfiguration",
];

/// implicitActions: action -> actions it implicitly allows.
pub(super) static IMPLICIT_ACTIONS: &[(&str, &[&str])] = &[
    ("s3:GetObjectVersion", &["s3:GetObject"]),
    ("s3tables:*", &["s3:AbortMultipartUpload", "s3:DeleteObject", "s3:GetObject", "s3:ListBucket", "s3:ListMultipartUploadParts", "s3:PutObject"]),
    ("s3tables:CreateTableBucket", &["s3tables:CreateWarehouse"]),
    ("s3tables:CreateWarehouse", &["s3tables:CreateTableBucket"]),
    ("s3tables:DeleteTable", &["s3:DeleteObject"]),
    ("s3tables:DeleteTableBucket", &["s3tables:DeleteWarehouse"]),
    ("s3tables:DeleteTableBucketEncryption", &["s3tables:DeleteWarehouseEncryption"]),
    ("s3tables:DeleteTableBucketPolicy", &["s3tables:DeleteWarehousePolicy"]),
    ("s3tables:DeleteWarehouse", &["s3tables:DeleteTableBucket"]),
    ("s3tables:DeleteWarehouseEncryption", &["s3tables:DeleteTableBucketEncryption"]),
    ("s3tables:DeleteWarehousePolicy", &["s3tables:DeleteTableBucketPolicy"]),
    ("s3tables:GetTableBucket", &["s3tables:GetWarehouse"]),
    ("s3tables:GetTableBucketEncryption", &["s3tables:GetWarehouseEncryption"]),
    ("s3tables:GetTableBucketMaintenanceConfiguration", &["s3tables:GetWarehouseMaintenanceConfiguration"]),
    ("s3tables:GetTableBucketPolicy", &["s3tables:GetWarehousePolicy"]),
    ("s3tables:GetTableData", &["s3:GetObject", "s3:ListMultipartUploadParts"]),
    ("s3tables:GetWarehouse", &["s3tables:GetTableBucket"]),
    ("s3tables:GetWarehouseEncryption", &["s3tables:GetTableBucketEncryption"]),
    ("s3tables:GetWarehouseMaintenanceConfiguration", &["s3tables:GetTableBucketMaintenanceConfiguration"]),
    ("s3tables:GetWarehousePolicy", &["s3tables:GetTableBucketPolicy"]),
    ("s3tables:ListTableBuckets", &["s3tables:ListWarehouses"]),
    ("s3tables:ListWarehouses", &["s3tables:ListTableBuckets"]),
    ("s3tables:PutTableBucketEncryption", &["s3tables:PutWarehouseEncryption"]),
    ("s3tables:PutTableBucketMaintenanceConfiguration", &["s3tables:PutWarehouseMaintenanceConfiguration"]),
    ("s3tables:PutTableBucketPolicy", &["s3tables:PutWarehousePolicy"]),
    ("s3tables:PutTableData", &["s3:AbortMultipartUpload", "s3:ListBucket", "s3:PutObject"]),
    ("s3tables:PutWarehouseEncryption", &["s3tables:PutTableBucketEncryption"]),
    ("s3tables:PutWarehouseMaintenanceConfiguration", &["s3tables:PutTableBucketMaintenanceConfiguration"]),
    ("s3tables:PutWarehousePolicy", &["s3tables:PutTableBucketPolicy"]),
];

/// IAMActionConditionKeyMap: action -> condition keys beyond CommonKeys.
pub(super) static IAM_ACTION_CONDITION_KEY_EXTRAS: &[(&str, &[&str])] = &[
    ("s3:*", &["s3:ExistingObjectTag", "s3:RequestObjectTag", "s3:RequestObjectTagKeys", "s3:delimiter", "s3:max-keys", "s3:object-lock-legal-hold", "s3:object-lock-mode", "s3:object-lock-remaining-retention-days", "s3:object-lock-retain-until-date", "s3:prefix", "s3:versionid", "s3:x-amz-copy-source", "s3:x-amz-metadata-directive", "s3:x-amz-server-side-encryption", "s3:x-amz-server-side-encryption-aws-kms-key-id", "s3:x-amz-server-side-encryption-customer-algorithm", "s3:x-amz-storage-class", "s3tables:KMSKeyArn", "s3tables:SSEAlgorithm", "s3tables:namespace", "s3tables:registerLocation", "s3tables:tableName", "s3tables:viewName", "sts:DurationSeconds", "svc:DurationSeconds"]),
    ("s3:AbortMultipartUpload", &[]),
    ("s3:BypassGovernanceRetention", &["s3:RequestObjectTag", "s3:RequestObjectTagKeys", "s3:object-lock-legal-hold", "s3:object-lock-mode", "s3:object-lock-remaining-retention-days", "s3:object-lock-retain-until-date", "s3:versionid"]),
    ("s3:CreateBucket", &[]),
    ("s3:DeleteObject", &["s3:versionid"]),
    ("s3:DeleteObjectTagging", &["s3:ExistingObjectTag", "s3:versionid"]),
    ("s3:DeleteObjectVersion", &["s3:versionid"]),
    ("s3:DeleteObjectVersionTagging", &["s3:ExistingObjectTag", "s3:versionid"]),
    ("s3:GetBucketLocation", &[]),
    ("s3:GetBucketObjectLockConfiguration", &[]),
    ("s3:GetBucketPolicyStatus", &[]),
    ("s3:GetBucketTagging", &[]),
    ("s3:GetObject", &["s3:ExistingObjectTag", "s3:versionid", "s3:x-amz-server-side-encryption", "s3:x-amz-server-side-encryption-aws-kms-key-id", "s3:x-amz-server-side-encryption-customer-algorithm"]),
    ("s3:GetObjectAttributes", &["s3:ExistingObjectTag"]),
    ("s3:GetObjectLegalHold", &[]),
    ("s3:GetObjectRetention", &["s3:versionid", "s3:x-amz-server-side-encryption", "s3:x-amz-server-side-encryption-aws-kms-key-id", "s3:x-amz-server-side-encryption-customer-algorithm"]),
    ("s3:GetObjectTagging", &["s3:ExistingObjectTag", "s3:versionid"]),
    ("s3:GetObjectVersion", &["s3:ExistingObjectTag", "s3:versionid"]),
    ("s3:GetObjectVersionAttributes", &["s3:ExistingObjectTag", "s3:versionid"]),
    ("s3:GetObjectVersionForReplication", &["s3:ExistingObjectTag", "s3:versionid"]),
    ("s3:GetObjectVersionTagging", &["s3:ExistingObjectTag", "s3:versionid"]),
    ("s3:GetReplicationConfiguration", &[]),
    ("s3:HeadBucket", &[]),
    ("s3:ListAllMyBuckets", &[]),
    ("s3:ListBucket", &["s3:delimiter", "s3:max-keys", "s3:prefix"]),
    ("s3:ListBucketMultipartUploads", &[]),
    ("s3:ListBucketVersions", &["s3:delimiter", "s3:max-keys", "s3:prefix"]),
    ("s3:ListMultipartUploadParts", &[]),
    ("s3:ListenBucketNotification", &[]),
    ("s3:ListenNotification", &[]),
    ("s3:PutBucketObjectLockConfiguration", &[]),
    ("s3:PutBucketTagging", &["s3:RequestObjectTag", "s3:RequestObjectTagKeys"]),
    ("s3:PutObject", &["s3:RequestObjectTag", "s3:RequestObjectTagKeys", "s3:object-lock-legal-hold", "s3:object-lock-mode", "s3:object-lock-retain-until-date", "s3:versionid", "s3:x-amz-copy-source", "s3:x-amz-metadata-directive", "s3:x-amz-server-side-encryption", "s3:x-amz-server-side-encryption-aws-kms-key-id", "s3:x-amz-server-side-encryption-customer-algorithm", "s3:x-amz-storage-class"]),
    ("s3:PutObjectFanOut", &[]),
    ("s3:PutObjectLegalHold", &["s3:object-lock-legal-hold", "s3:versionid", "s3:x-amz-server-side-encryption", "s3:x-amz-server-side-encryption-aws-kms-key-id", "s3:x-amz-server-side-encryption-customer-algorithm"]),
    ("s3:PutObjectRetention", &["s3:object-lock-mode", "s3:object-lock-remaining-retention-days", "s3:object-lock-retain-until-date", "s3:versionid", "s3:x-amz-server-side-encryption", "s3:x-amz-server-side-encryption-aws-kms-key-id", "s3:x-amz-server-side-encryption-customer-algorithm"]),
    ("s3:PutObjectTagging", &["s3:ExistingObjectTag", "s3:RequestObjectTag", "s3:RequestObjectTagKeys", "s3:versionid"]),
    ("s3:PutObjectVersionTagging", &["s3:ExistingObjectTag", "s3:RequestObjectTag", "s3:RequestObjectTagKeys", "s3:versionid"]),
    ("s3:PutReplicationConfiguration", &[]),
    ("s3:ReplicateDelete", &["s3:ExistingObjectTag", "s3:versionid"]),
    ("s3:ReplicateObject", &["s3:ExistingObjectTag", "s3:versionid"]),
    ("s3:ReplicateTags", &["s3:ExistingObjectTag", "s3:versionid"]),
    ("s3:ResetBucketReplicationState", &[]),
    ("s3:RestoreObject", &[]),
    ("s3:UpdateObjectEncryption", &["s3:versionid", "s3:x-amz-server-side-encryption", "s3:x-amz-server-side-encryption-aws-kms-key-id", "s3:x-amz-server-side-encryption-customer-algorithm"]),
];

/// tableActionConditionKeyMap: action -> condition keys beyond CommonKeys.
pub(super) static TABLE_ACTION_CONDITION_KEY_EXTRAS: &[(&str, &[&str])] = &[
    ("s3tables:*", &["s3tables:KMSKeyArn", "s3tables:SSEAlgorithm", "s3tables:namespace", "s3tables:registerLocation", "s3tables:tableName", "s3tables:viewName"]),
    ("s3tables:CreateNamespace", &["s3tables:namespace"]),
    ("s3tables:CreateTable", &["s3tables:KMSKeyArn", "s3tables:SSEAlgorithm", "s3tables:namespace", "s3tables:tableName"]),
    ("s3tables:CreateTableBucket", &["s3tables:KMSKeyArn", "s3tables:SSEAlgorithm"]),
    ("s3tables:CreateView", &["s3tables:namespace", "s3tables:viewName"]),
    ("s3tables:CreateWarehouse", &["s3tables:KMSKeyArn", "s3tables:SSEAlgorithm"]),
    ("s3tables:DeleteNamespace", &["s3tables:namespace"]),
    ("s3tables:DeleteTable", &["s3tables:namespace", "s3tables:tableName"]),
    ("s3tables:DeleteTableBucket", &[]),
    ("s3tables:DeleteTableBucketEncryption", &[]),
    ("s3tables:DeleteTableBucketPolicy", &[]),
    ("s3tables:DeleteTablePolicy", &["s3tables:namespace", "s3tables:tableName"]),
    ("s3tables:DeleteView", &["s3tables:namespace", "s3tables:viewName"]),
    ("s3tables:DeleteWarehouse", &[]),
    ("s3tables:DeleteWarehouseEncryption", &[]),
    ("s3tables:DeleteWarehousePolicy", &[]),
    ("s3tables:GetConfig", &[]),
    ("s3tables:GetNamespace", &["s3tables:namespace"]),
    ("s3tables:GetTable", &["s3tables:namespace", "s3tables:tableName"]),
    ("s3tables:GetTableBucket", &[]),
    ("s3tables:GetTableBucketEncryption", &[]),
    ("s3tables:GetTableBucketMaintenanceConfiguration", &[]),
    ("s3tables:GetTableBucketPolicy", &[]),
    ("s3tables:GetTableData", &["s3tables:namespace", "s3tables:tableName"]),
    ("s3tables:GetTableEncryption", &["s3tables:namespace", "s3tables:tableName"]),
    ("s3tables:GetTableMaintenanceConfiguration", &["s3tables:namespace", "s3tables:tableName"]),
    ("s3tables:GetTableMaintenanceJobStatus", &["s3tables:namespace", "s3tables:tableName"]),
    ("s3tables:GetTableMetadataLocation", &["s3tables:namespace", "s3tables:tableName"]),
    ("s3tables:GetTablePolicy", &["s3tables:namespace", "s3tables:tableName"]),
    ("s3tables:GetView", &["s3tables:namespace", "s3tables:viewName"]),
    ("s3tables:GetWarehouse", &[]),
    ("s3tables:GetWarehouseEncryption", &[]),
    ("s3tables:GetWarehouseMaintenanceConfiguration", &[]),
    ("s3tables:GetWarehousePolicy", &[]),
    ("s3tables:ListNamespaces", &["s3tables:namespace"]),
    ("s3tables:ListTableBuckets", &[]),
    ("s3tables:ListTables", &["s3tables:namespace"]),
    ("s3tables:ListTagsForResource", &[]),
    ("s3tables:ListViews", &["s3tables:namespace"]),
    ("s3tables:ListWarehouses", &[]),
    ("s3tables:PutTableBucketEncryption", &["s3tables:KMSKeyArn", "s3tables:SSEAlgorithm"]),
    ("s3tables:PutTableBucketMaintenanceConfiguration", &[]),
    ("s3tables:PutTableBucketPolicy", &[]),
    ("s3tables:PutTableData", &["s3tables:namespace", "s3tables:tableName"]),
    ("s3tables:PutTableEncryption", &["s3tables:KMSKeyArn", "s3tables:SSEAlgorithm", "s3tables:namespace", "s3tables:tableName"]),
    ("s3tables:PutTableMaintenanceConfiguration", &["s3tables:namespace", "s3tables:tableName"]),
    ("s3tables:PutTablePolicy", &["s3tables:namespace", "s3tables:tableName"]),
    ("s3tables:PutWarehouseEncryption", &["s3tables:KMSKeyArn", "s3tables:SSEAlgorithm"]),
    ("s3tables:PutWarehouseMaintenanceConfiguration", &[]),
    ("s3tables:PutWarehousePolicy", &[]),
    ("s3tables:RegisterTable", &["s3tables:namespace", "s3tables:registerLocation", "s3tables:tableName"]),
    ("s3tables:RegisterView", &["s3tables:namespace", "s3tables:registerLocation", "s3tables:viewName"]),
    ("s3tables:RenameTable", &["s3tables:namespace", "s3tables:tableName"]),
    ("s3tables:RenameView", &["s3tables:namespace", "s3tables:viewName"]),
    ("s3tables:TableMetrics", &["s3tables:namespace", "s3tables:tableName"]),
    ("s3tables:TagResource", &[]),
    ("s3tables:UntagResource", &[]),
    ("s3tables:UpdateNamespaceProperties", &["s3tables:namespace"]),
    ("s3tables:UpdateTable", &["s3tables:namespace", "s3tables:tableName"]),
    ("s3tables:UpdateTableMetadataLocation", &["s3tables:namespace", "s3tables:tableName"]),
    ("s3tables:UpdateView", &["s3tables:namespace", "s3tables:viewName"]),
];

