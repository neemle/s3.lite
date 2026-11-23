// Name tables of the Go policy package (v3.16.1), kept as plain source; tests/it/go_diff.rs compares them with the
// tables the Go program dumps (tests/fixtures/go_policy).
use base64::Engine as _;
use std::fmt::Write as _;

/// canned_statement - an Allow statement without a Sid and without conditions.
fn canned_statement(actions: ActionSet, resources: ResourceSet) -> Statement {
    Statement { effect: ALLOW, actions: actions, resources: resources, ..Default::default() }
}

/// canned - a canned policy of the default version.
fn canned(name: &str, statements: Vec<Statement>) -> DefaultPolicy {
    DefaultPolicy { name: name.to_string(), definition: Policy { id: ID(String::new()), version: DEFAULT_VERSION.to_string(), statements: statements } }
}

fn canned_readwrite() -> DefaultPolicy {
    canned("readwrite", vec![canned_statement(new_action_set([ALL_ACTIONS]), new_resource_set([new_resource("*")]))])
}

fn canned_readonly() -> DefaultPolicy {
    canned("readonly", vec![canned_statement(new_action_set([GET_BUCKET_LOCATION_ACTION, GET_OBJECT_ACTION]), new_resource_set([new_resource("*")]))])
}

fn canned_consolereadonly() -> DefaultPolicy {
    canned("consolereadonly", vec![canned_statement(new_action_set([GET_BUCKET_LOCATION_ACTION, GET_OBJECT_ACTION, LIST_BUCKET_ACTION]), new_resource_set([new_resource("*")]))])
}

fn canned_writeonly() -> DefaultPolicy {
    canned("writeonly", vec![canned_statement(new_action_set([PUT_OBJECT_ACTION]), new_resource_set([new_resource("*")]))])
}

fn canned_diagnostics() -> DefaultPolicy {
    canned("diagnostics", vec![canned_statement(new_action_set([PROFILING_ADMIN_ACTION, TRACE_ADMIN_ACTION, CONSOLE_LOG_ADMIN_ACTION, SERVER_INFO_ADMIN_ACTION, TOP_LOCKS_ADMIN_ACTION, HEALTH_INFO_ADMIN_ACTION, BANDWIDTH_MONITOR_ACTION, PROMETHEUS_ADMIN_ACTION, ]), new_resource_set([new_resource("*")]))])
}

fn canned_tables_admin() -> DefaultPolicy {
    canned("tablesAdmin", vec![canned_statement(new_action_set([ALL_S3_TABLES_ACTIONS]), new_resource_set([new_s3_tables_resource("*")]))])
}

fn canned_iam_admin() -> DefaultPolicy {
    canned("iamAdmin", vec![canned_statement(new_action_set([CREATE_USER_ADMIN_ACTION, DELETE_USER_ADMIN_ACTION, LIST_USERS_ADMIN_ACTION, ENABLE_USER_ADMIN_ACTION, DISABLE_USER_ADMIN_ACTION, GET_USER_ADMIN_ACTION, ADD_USER_TO_GROUP_ADMIN_ACTION, REMOVE_USER_FROM_GROUP_ADMIN_ACTION, GET_GROUP_ADMIN_ACTION, LIST_GROUPS_ADMIN_ACTION, ENABLE_GROUP_ADMIN_ACTION, DISABLE_GROUP_ADMIN_ACTION, CREATE_POLICY_ADMIN_ACTION, DELETE_POLICY_ADMIN_ACTION, GET_POLICY_ADMIN_ACTION, ATTACH_POLICY_ADMIN_ACTION, UPDATE_POLICY_ASSOCIATION_ACTION, LIST_USER_POLICIES_ADMIN_ACTION, CREATE_SERVICE_ACCOUNT_ADMIN_ACTION, UPDATE_SERVICE_ACCOUNT_ADMIN_ACTION, REMOVE_SERVICE_ACCOUNT_ADMIN_ACTION, LIST_SERVICE_ACCOUNTS_ADMIN_ACTION, LIST_TEMPORARY_ACCOUNTS_ADMIN_ACTION, EXPORT_IAM_ACTION, IMPORT_IAM_ACTION, ]), new_resource_set(()))])
}

fn canned_infra_admin() -> DefaultPolicy {
    canned("infraAdmin", vec![canned_statement(new_action_set([SERVER_UPDATE_ADMIN_ACTION, SERVICE_RESTART_ADMIN_ACTION, SERVICE_STOP_ADMIN_ACTION, SERVICE_FREEZE_ADMIN_ACTION, SERVICE_CORDON_ADMIN_ACTION, SERVER_INFO_ADMIN_ACTION, STORAGE_INFO_ADMIN_ACTION, CONFIG_UPDATE_ADMIN_ACTION, HEAL_ADMIN_ACTION, FORCE_UNLOCK_ADMIN_ACTION, DECOMMISSION_ADMIN_ACTION, REBALANCE_ADMIN_ACTION, SET_BUCKET_QUOTA_ADMIN_ACTION, GET_BUCKET_QUOTA_ADMIN_ACTION, SET_TIER_ACTION, LIST_TIER_ACTION, LICENSE_INFO_ADMIN_ACTION, DATA_USAGE_INFO_ADMIN_ACTION, IMPORT_BUCKET_METADATA_ACTION, EXPORT_BUCKET_METADATA_ACTION, START_BATCH_JOB_ACTION, LIST_BATCH_JOBS_ACTION, DESCRIBE_BATCH_JOB_ACTION, CANCEL_BATCH_JOB_ACTION, GENERATE_BATCH_JOB_ACTION, INVENTORY_CONTROL_ACTION, CLUSTER_INFO_ACTION, POOL_LIST_ACTION, POOL_INFO_ACTION, NODE_LIST_ACTION, NODE_INFO_ACTION, SET_INFO_ACTION, DRIVE_LIST_ACTION, DRIVE_INFO_ACTION, ]), new_resource_set(()))])
}

fn canned_tables_read_write() -> DefaultPolicy {
    canned("tablesReadWrite", vec![canned_statement(new_action_set([S3_TABLES_GET_WAREHOUSE_ACTION, S3_TABLES_GET_WAREHOUSE_ENCRYPTION_ACTION, S3_TABLES_GET_WAREHOUSE_MAINTENANCE_CONFIGURATION_ACTION, S3_TABLES_GET_WAREHOUSE_POLICY_ACTION, S3_TABLES_LIST_WAREHOUSES_ACTION, S3_TABLES_GET_NAMESPACE_ACTION, S3_TABLES_LIST_NAMESPACES_ACTION, S3_TABLES_UPDATE_NAMESPACE_PROPERTIES_ACTION, S3_TABLES_GET_TABLE_ACTION, S3_TABLES_LIST_TABLES_ACTION, S3_TABLES_GET_TABLE_DATA_ACTION, S3_TABLES_PUT_TABLE_DATA_ACTION, S3_TABLES_GET_TABLE_ENCRYPTION_ACTION, S3_TABLES_GET_TABLE_MAINTENANCE_CONFIGURATION_ACTION, S3_TABLES_GET_TABLE_MAINTENANCE_JOB_STATUS_ACTION, S3_TABLES_GET_TABLE_METADATA_LOCATION_ACTION, S3_TABLES_GET_TABLE_POLICY_ACTION, S3_TABLES_CREATE_TABLE_ACTION, S3_TABLES_UPDATE_TABLE_ACTION, S3_TABLES_UPDATE_TABLE_METADATA_LOCATION_ACTION, S3_TABLES_RENAME_TABLE_ACTION, S3_TABLES_REGISTER_TABLE_ACTION, S3_TABLES_GET_VIEW_ACTION, S3_TABLES_LIST_VIEWS_ACTION, S3_TABLES_CREATE_VIEW_ACTION, S3_TABLES_UPDATE_VIEW_ACTION, S3_TABLES_RENAME_VIEW_ACTION, S3_TABLES_DELETE_VIEW_ACTION, S3_TABLES_REGISTER_VIEW_ACTION, S3_TABLES_GET_CONFIG_ACTION, S3_TABLES_TABLE_METRICS_ACTION, ]), new_resource_set([new_s3_tables_resource("*")]))])
}

fn canned_tables_read_only() -> DefaultPolicy {
    canned("tablesReadOnly", vec![canned_statement(new_action_set([S3_TABLES_GET_WAREHOUSE_ACTION, S3_TABLES_GET_WAREHOUSE_ENCRYPTION_ACTION, S3_TABLES_GET_WAREHOUSE_MAINTENANCE_CONFIGURATION_ACTION, S3_TABLES_GET_WAREHOUSE_POLICY_ACTION, S3_TABLES_LIST_WAREHOUSES_ACTION, S3_TABLES_GET_NAMESPACE_ACTION, S3_TABLES_LIST_NAMESPACES_ACTION, S3_TABLES_GET_TABLE_ACTION, S3_TABLES_LIST_TABLES_ACTION, S3_TABLES_GET_TABLE_DATA_ACTION, S3_TABLES_GET_TABLE_ENCRYPTION_ACTION, S3_TABLES_GET_TABLE_MAINTENANCE_CONFIGURATION_ACTION, S3_TABLES_GET_TABLE_MAINTENANCE_JOB_STATUS_ACTION, S3_TABLES_GET_TABLE_METADATA_LOCATION_ACTION, S3_TABLES_GET_TABLE_POLICY_ACTION, S3_TABLES_GET_VIEW_ACTION, S3_TABLES_LIST_VIEWS_ACTION, S3_TABLES_GET_CONFIG_ACTION, S3_TABLES_TABLE_METRICS_ACTION, ]), new_resource_set([new_s3_tables_resource("*")]))])
}

fn canned_console_admin() -> DefaultPolicy {
    canned("consoleAdmin", vec![canned_statement(new_action_set([ALL_ADMIN_ACTIONS]), new_resource_set(())), canned_statement(new_action_set([ALL_KMS_ACTIONS]), new_resource_set(())), canned_statement(new_action_set([ALL_ACTIONS]), new_resource_set([new_resource("*")])), canned_statement(new_action_set([ALL_S3_TABLES_ACTIONS]), new_resource_set([new_s3_tables_resource("*")]))])
}

/// DefaultPolicies - list of canned policies available in s3.lite.
pub(crate) fn default_policies() -> Vec<DefaultPolicy> {
    vec![canned_readwrite(), canned_readonly(), canned_consolereadonly(), canned_writeonly(), canned_diagnostics(), canned_tables_admin(), canned_iam_admin(), canned_infra_admin(), canned_tables_read_write(), canned_tables_read_only(), canned_console_admin()]
}
