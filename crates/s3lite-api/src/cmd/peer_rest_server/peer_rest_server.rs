use crate::cmd::*;
use crate::prelude::*;
use crate::internal::{grid, logger};
use s3lite_ctx::Ctx;
use crate::admin_types;
use s3lite_time::Timestamp;
use crate::cmd::metacache::Metacache;
use s3lite_services::cmd::get_local_background_heal_status;
use tokio::sync::mpsc;
use s3lite_kernel::domain::kernel::gojson;
use crate::admin_types::logger::log;
use crate::internal::bucket::bandwidth;
use futures::FutureExt;
use crate::cmd::rest_kit::{
    PeerErr, RestReq, empty_reply, gob_bytes, gob_reply, keepalive_response, named, receiver_body,
};
use crate::domain::kernel::units;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use futures::future::{BoxFuture, FutureExt};
use http::StatusCode;
use s3lite_rpc_client::gob;
use std::sync::atomic::Ordering;
use crate::cmd::peer_rest_server::peer_log::{no_payload, required_value};
use crate::cmd::peer_rest_server::peer_reply::PeerReply;

// To abstract a node over network.
pub(crate) struct PeerRESTServer {
    /// The process state this server reads (an explicit dependency, not a process-wide accessor).
    pub app: &'static AppState,
    /// The ports of the node facts and the configuration snapshots this handler set reads (DOS-106).
    pub host: HostPorts<'static>,
}

impl PeerRESTServer {
/// The handler set over a process state (the ports are taken from it once).
    pub fn of(app: &'static AppState) -> Self {
        Self { app, host: app.host_ports() }
    }
}

impl PeerRESTServer {
/// The object layer; a server that has not started it yet answers ServerNotInitialized.
    pub(crate) fn object_layer(&self) -> Result<Arc<dyn ObjectLayer>> {
        self.app.infra.object_layer().ok_or_else(|| PeerError::ServerNotInitialized.into())
    }
}

impl PeerRESTServer {
// GetLocksHandler - returns list of lock from the server.
    pub(crate) async fn get_locks_handler(&self, _: &mut grid::MSS) -> (LocalLockMap, Option<grid::RemoteErr>) {
        let res = self.app.infra.lock_server.dup_lock_map();
        (res, None)
    }

// DeletePolicyHandler - deletes a policy on the server.
    pub(crate) async fn delete_policy_handler(&self, mss: &mut grid::MSS) -> PeerReply<grid::NoPayload> {
        let result = async {
            self.object_layer()?;
            let policy_name = required_value(mss, PEER_REST_POLICY, "policyName is missing")?;
            self.app.iam.iam_sys.delete_policy(&Ctx::background(), &policy_name, false).await
        };
        no_payload(result.await)
    }

// LoadPolicyHandler - reloads a policy on the server.
    pub(crate) async fn load_policy_handler(&self, mss: &mut grid::MSS) -> PeerReply<grid::NoPayload> {
        let result = async {
            self.object_layer()?;
            let policy_name = required_value(mss, PEER_REST_POLICY, "policyName is missing")?;
            self.app.iam.iam_sys.load_policy(&Ctx::background(), &policy_name).await
        };
        no_payload(result.await)
    }

// LoadPolicyMappingHandler - reloads a policy mapping on the server.
    pub(crate) async fn load_policy_mapping_handler(&self, mss: &mut grid::MSS) -> PeerReply<grid::NoPayload> {
        let result = async {
            self.object_layer()?;
            let user_or_group = required_value(mss, PEER_REST_USER_OR_GROUP, "user-or-group is missing")?;
            let user_type_text = mss.get_value(PEER_REST_USER_TYPE);
            let user_type = user_type_text.parse::<isize>().map_err(|err| anyhow!("user-type `{user_type_text}` is invalid: {err}"))?;
            let is_group = mss.get_value(PEER_REST_IS_GROUP) == "true";
            self.app.iam.iam_sys.load_policy_mapping(&Ctx::background(), &user_or_group, user_type as IAMUserType, is_group).await
        };
        no_payload(result.await)
    }

// DeleteServiceAccountHandler - deletes a service account on the server.
    pub(crate) async fn delete_service_account_handler(&self, mss: &mut grid::MSS) -> PeerReply<grid::NoPayload> {
        let result = async {
            self.object_layer()?;
            let access_key = required_value(mss, PEER_REST_USER, "service account name is missing")?;
            let ctx = GLOBAL_CONTEXT.with_timeout(DEFAULT_CONTEXT_TIMEOUT);
            let _defer = scopeguard::guard((), |_| ctx.cancel());
            self.app.iam.iam_sys.load_service_account(&ctx, &access_key).await
        };
        no_payload(result.await)
    }

// LoadServiceAccountHandler - reloads a service account on the server.
    pub(crate) async fn load_service_account_handler(&self, mss: &mut grid::MSS) -> PeerReply<grid::NoPayload> {
        let result = async {
            self.object_layer()?;
            let access_key = required_value(mss, PEER_REST_USER, "service account name is missing")?;
            self.app.iam.iam_sys.load_service_account(&Ctx::background(), &access_key).await
        };
        no_payload(result.await)
    }

// DeleteUserHandler reloads the state committed by another node. A delayed
    // notification must not delete an identity recreated since that commit.
    pub(crate) async fn delete_user_handler(&self, mss: &mut grid::MSS) -> PeerReply<grid::NoPayload> {
        let result = async {
            self.object_layer()?;
            let access_key = required_value(mss, PEER_REST_USER, "username is missing")?;
            let ctx = GLOBAL_CONTEXT.with_timeout(DEFAULT_CONTEXT_TIMEOUT);
            let _defer = scopeguard::guard((), |_| ctx.cancel());
            self.app.iam.iam_sys.load_user_after_delete(&ctx, &access_key).await
        };
        no_payload(result.await)
    }

// LoadUserHandler - reloads a user on the server.
    pub(crate) async fn load_user_handler(&self, mss: &mut grid::MSS) -> PeerReply<grid::NoPayload> {
        let result = async {
            self.object_layer()?;
            let access_key = required_value(mss, PEER_REST_USER, "username is missing")?;
            let temp = crate::domain::kernel::parse::parse_bool(&mss.get_value(PEER_REST_USER_TEMP))?;
            let user_type = if temp { STS_USER } else { REG_USER };
            let ctx = GLOBAL_CONTEXT.with_timeout(DEFAULT_CONTEXT_TIMEOUT);
            let _defer = scopeguard::guard((), |_| ctx.cancel());
            self.app.iam.iam_sys.load_user_by_access_key(&ctx, &access_key, user_type).await
        };
        no_payload(result.await)
    }

// LoadGroupHandler - reloads group along with members list.
    pub(crate) async fn load_group_handler(&self, mss: &mut grid::MSS) -> PeerReply<grid::NoPayload> {
        let result = async {
            self.object_layer()?;
            let group = required_value(mss, PEER_REST_GROUP, "group is missing")?;
            self.app.iam.iam_sys.load_group(&Ctx::background(), &group).await
        };
        no_payload(result.await)
    }

pub(crate) async fn local_storage_info_handler(&self, mss: &mut grid::MSS) -> (grid::JSON<admin_types::StorageInfo>, Option<grid::RemoteErr>) {
        let Some(obj_layer) = self.app.infra.object_layer() else {
            return (ADMIN_TYPES_STORAGE_INFO.new_json(), grid::new_remote_err(Some(&anyhow::Error::new(PeerError::ServerNotInitialized))));
        };

        let metrics = match crate::domain::kernel::parse::parse_bool(&mss.get_value(PEER_REST_METRICS)) {
            Ok(metrics) => metrics,
            Err(err) => {
                return (ADMIN_TYPES_STORAGE_INFO.new_json(), grid::new_remote_err(Some(&anyhow::Error::from(err))));
            }
        };
        let info = obj_layer.local_storage_info(&Ctx::background(), metrics).await;
        (ADMIN_TYPES_STORAGE_INFO.new_json_with(Box::new(info)), None)
    }

// ServerInfoHandler - returns Server Info
    pub async fn server_info_handler(&self, parameters: &mut grid::MSS) -> (grid::JSON<admin_types::ServerProperties>, Option<grid::RemoteErr>) {
        let host = self.host.node.local_node_name();
        let metrics = match crate::domain::kernel::parse::parse_bool(&parameters.get_value(PEER_REST_METRICS)) {
            Ok(metrics) => metrics,
            Err(err) => {
                return (ADMIN_TYPES_SERVER_PROPERTIES.new_json(), grid::new_remote_err(Some(&anyhow::Error::from(err))));
            }
        };
        let info = get_local_server_property(self.app, self.host.node.endpoints(), Some(host.as_str()), metrics).await;
        (ADMIN_TYPES_SERVER_PROPERTIES.new_json_with(Box::new(info)), None)
    }

// GetCPUsHandler - returns CPU info.
    pub(crate) async fn get_cp_us_handler(&self, _: &mut grid::MSS) -> (grid::JSON<admin_types::CPUs>, Option<grid::RemoteErr>) {
        let info = admin_types::get_cp_us(&Ctx::background(), &self.host.node.local_node_name()).await;
        (ADMIN_TYPES_CP_US.new_json_with(Box::new(info)), None)
    }

// GetNetInfoHandler - returns network information.
    pub(crate) async fn get_net_info_handler(&self, _: &mut grid::MSS) -> (grid::JSON<admin_types::NetInfo>, Option<grid::RemoteErr>) {
        let info = admin_types::get_net_info(&self.host.node.local_node_name(), &self.app.infra.internode_interface.read());
        (ADMIN_TYPES_NET_INFO.new_json_with(Box::new(info)), None)
    }

// GetPartitionsHandler - returns disk partition information.
    pub(crate) async fn get_partitions_handler(&self, _: &mut grid::MSS) -> (grid::JSON<admin_types::Partitions>, Option<grid::RemoteErr>) {
        let info = admin_types::get_partitions(&Ctx::background(), &self.host.node.local_node_name()).await;
        (ADMIN_TYPES_PARTITIONS.new_json_with(Box::new(info)), None)
    }

// GetOSInfoHandler - returns operating system's information.
    pub(crate) async fn get_os_info_handler(&self, _: &mut grid::MSS) -> (grid::JSON<admin_types::OSInfo>, Option<grid::RemoteErr>) {
        let info = admin_types::get_os_info(&Ctx::background(), &self.host.node.local_node_name()).await;
        (ADMIN_TYPES_OS_INFO.new_json_with(Box::new(info)), None)
    }

// GetProcInfoHandler - returns this s3.lite process information.
    pub(crate) async fn get_proc_info_handler(&self, _: &mut grid::MSS) -> (grid::JSON<admin_types::ProcInfo>, Option<grid::RemoteErr>) {
        let info = admin_types::get_proc_info(&Ctx::background(), &self.host.node.local_node_name()).await;
        (ADMIN_TYPES_PROC_INFO.new_json_with(Box::new(info)), None)
    }

// GetMemInfoHandler - returns memory information.
    pub(crate) async fn get_mem_info_handler(&self, _: &mut grid::MSS) -> (grid::JSON<admin_types::MemInfo>, Option<grid::RemoteErr>) {
        let info = admin_types::get_mem_info(&Ctx::background(), &self.host.node.local_node_name()).await;
        (ADMIN_TYPES_MEM_INFO.new_json_with(Box::new(info)), None)
    }

// GetMetricsHandler - returns server metrics.
    pub(crate) async fn get_metrics_handler(&self, parameters: &mut grid::URLValues) -> (grid::JSON<RealtimeMetrics>, Option<grid::RemoteErr>) {
        let values = parameters.get_all_values();
        let types: admin_types::MetricType;
        let requested = values.get_value(PEER_REST_METRICS_TYPES).parse::<u64>().unwrap_or(0);
        if requested != 0 {
            types = admin_types::MetricType(requested);
        } else {
            types = admin_types::METRICS_ALL;
        }

        let mut disk_map: HashSet<String> = HashSet::new();
        for disk in values.0.get(PEER_REST_DISK).cloned().unwrap_or_default() {
            disk_map.insert(disk);
        }

        let mut host_map: HashSet<String> = HashSet::new();
        for host in values.0.get(PEER_REST_HOST).cloned().unwrap_or_default() {
            host_map.insert(host);
        }

        let info = collect_local_metrics(self.app, types, &CollectMetricsOpts {
            disks: disk_map,
            hosts: host_map,
            job_id: values.get_value(PEER_REST_JOB_ID),
            dep_id: values.get_value(PEER_REST_DEP_ID),
        }).await;
        (ADMIN_TYPES_REALTIME_METRICS.new_json_with(Box::new(info)), None)
    }
}
