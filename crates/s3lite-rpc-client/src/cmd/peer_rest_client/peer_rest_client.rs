use s3lite_urlkit as url;
use crate::internal::http as xhttp;
use crate::internal::ioutil as xioutil;
use crate::pkg::net as xnet;
use s3lite_types::cmd::{BucketInfo, BucketStats, BucketStatsMap, StorageInfo, VolInfo};
use s3lite_types::cmd::bucket_options::BucketOptions;
use std::sync::{Arc, LazyLock};
use crate::internal::{grid, logger, rest};
use crate::internal::bucket::bandwidth;
use crate::{admin_types, gob};
use crate::cmd::storage_rest_client::{is_network_error, wait_for_http_response};
use crate::env::{RpcClientHost, internode_transport};
use crate::logging::{bug_log_if, peers_log_if};
use s3lite_rpc_proto::cmd::{
    PEER_RESTURL, PEER_REST_BUCKET, PEER_REST_BUCKETS, PEER_REST_DURATION, PEER_REST_GROUP,
    PEER_REST_IS_GROUP, PEER_REST_LOG_MASK, PEER_REST_METHOD_COMMIT_BINARY,
    PEER_REST_METHOD_DEV_NULL, PEER_REST_METHOD_DOWNLOAD_PROFILING_DATA,
    PEER_REST_METHOD_DRIVE_SPEED_TEST, PEER_REST_METHOD_GET_REPLICATION_MRF,
    PEER_REST_METHOD_HEALTH, PEER_REST_METHOD_NETPERF, PEER_REST_METHOD_START_PROFILING,
    PEER_REST_METHOD_VERIFY_BINARY, PEER_REST_METRICS, PEER_REST_PATH, PEER_REST_POLICY,
    PEER_REST_PROFILER, PEER_REST_RELEASE_INFO, PEER_REST_SHA256_SUM, PEER_REST_START_REBALANCE,
    PEER_REST_UPLOAD_ID, PEER_REST_USER, PEER_REST_USER_OR_GROUP, PEER_REST_USER_TEMP,
    PEER_REST_USER_TYPE,
};
use anyhow::anyhow;
use std::collections::HashMap;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::IAMUserType;
use crate::prelude::Result;
use s3lite_types::cmd::endpoint::EndpointServerPools;
use std::time::Duration;
use tokio::sync::mpsc;
use s3lite_kernel::domain::kernel::gojson;
use crate::cmd::peer_rest_client::constants::{DELETE_BUCKET_METADATA_RPC, DELETE_POLICY_RPC, DELETE_SVC_ACT_RPC, DELETE_USER_RPC, GET_ALL_BUCKET_STATS_RPC, GET_BUCKET_STATS_RPC, GET_CP_US_HANDLER, GET_MEM_INFO_RPC, GET_NET_INFO_RPC, GET_OS_INFO_RPC, GET_PARTITIONS_RPC, GET_PROC_INFO_RPC, GET_SYS_CONFIG_RPC, GET_SYS_ERRORS_RPC, GET_SYS_SERVICES_RPC, LOAD_BUCKET_METADATA_RPC, LOAD_POLICY_MAPPING_RPC, LOAD_POLICY_RPC, LOAD_USER_RPC, LOCAL_STORAGE_INFO_RPC, SERVER_INFO_RPC};
use crate::cmd::peer_rest_client::peer_rest::as_requester;
use crate::cmd::peer_rest_client::peer_reach_error::PeerReachError;
use crate::cmd::peer_rest_client::peer_request::PeerRequest;

// rest::RoundTripper over a reqwest client (the internode transport): the impl lives next to the trait, in s3lite-http.

// client to talk to peer Nodes.
pub struct PeerRESTClient {
    pub host: xnet::Host,
    pub rest_client: Arc<rest::Client>,
    pub grid_host: String,
    // Function that returns the grid connection for this peer when initialized.
    // Will return nil if the grid connection is not initialized yet.
    pub grid_conn: Box<dyn Fn() -> Option<Arc<grid::Connection>> + Send + Sync>,
}

impl PeerRESTClient {
// Wrapper to restClient.Call to handle network errors, in case of network error the connection is marked disconnected
    // permanently. The only way to restore the connection is at the xl-sets layer by xlsets.monitorAndConnectEndpoints()
    // after verifying format.json
    // NOTE: Go checks `client == nil` => errPeerNotReachable; callers hold Option<Arc<peerRESTClient>> here, see callWithContextOpt.
    pub async fn call_with_context(&self, ctx: &grid::Ctx, method: &str, request: PeerRequest) -> Result<Box<dyn xioutil::IoReadCloser + Send>> {
        let values = request.values.unwrap_or_default();

        let resp_body = self.rest_client.call(&ctx.to_token(), rest::RestCall::new(method, &values).with_body(request.body, request.length)).await;
        match resp_body {
            Ok(value) => Ok(value),
            Err(err) => {
                if xnet::is_network_or_host_down(&err, true) {
                    return Err(anyhow::Error::new(PeerReachError::PeerNotReachable));
                }

                Err(err)
            }
        }
    }

// Stringer provides a canonicalized representation of node.
    pub fn string(&self) -> String {
        self.host.string()
    }

// IsOnline returns true if the peer client is online.
    pub fn is_online(&self) -> bool {
        let connection = (self.grid_conn)();
        if connection.is_none() {
            return false;
        }
        let connection = connection.unwrap();
        self.rest_client.is_online() || connection.state() == grid::STATE_CONNECTED
    }

// Close - marks the client as closed.
    pub fn close(&self) -> Result<()> {
        self.rest_client.close();
        Ok(())
    }

// LocalStorageInfo - fetch server information for a remote node.
    pub async fn local_storage_info(&self, ctx: &grid::Ctx, metrics: bool) -> Result<StorageInfo> {
        let connection = (self.grid_conn)();
        let response = LOCAL_STORAGE_INFO_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss_with(HashMap::from([
            (PEER_REST_METRICS.to_string(), metrics.to_string()),
        ]))).await?;
        Ok(response.value_or_zero())
    }

// ServerInfo - fetch server information for a remote node.
    pub async fn server_info(&self, ctx: &grid::Ctx, metrics: bool) -> Result<admin_types::ServerProperties> {
        let connection = (self.grid_conn)();
        let response = SERVER_INFO_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss_with(HashMap::from([(PEER_REST_METRICS.to_string(), metrics.to_string())]))).await?;
        Ok(response.value_or_zero())
    }

// GetCPUs - fetch CPU information for a remote node.
    pub async fn get_cp_us(&self, ctx: &grid::Ctx) -> Result<admin_types::CPUs> {
        let connection = (self.grid_conn)();
        let response = GET_CP_US_HANDLER.call(ctx.clone(), as_requester(&connection), grid::new_mss()).await?;
        Ok(response.value_or_zero())
    }

// GetNetInfo - fetch network information for a remote node.
    pub async fn get_net_info(&self, ctx: &grid::Ctx) -> Result<admin_types::NetInfo> {
        let connection = (self.grid_conn)();
        let response = GET_NET_INFO_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss()).await?;
        Ok(response.value_or_zero())
    }

// GetPartitions - fetch disk partition information for a remote node.
    pub async fn get_partitions(&self, ctx: &grid::Ctx) -> Result<admin_types::Partitions> {
        let connection = (self.grid_conn)();
        let response = GET_PARTITIONS_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss()).await?;
        Ok(response.value_or_zero())
    }

// GetOSInfo - fetch OS information for a remote node.
    pub async fn get_os_info(&self, ctx: &grid::Ctx) -> Result<admin_types::OSInfo> {
        let connection = (self.grid_conn)();
        let response = GET_OS_INFO_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss()).await?;
        Ok(response.value_or_zero())
    }

// GetSELinuxInfo - fetch SELinux information for a remote node.
    pub async fn get_se_linux_info(&self, ctx: &grid::Ctx) -> Result<admin_types::SysServices> {
        let connection = (self.grid_conn)();
        let response = GET_SYS_SERVICES_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss()).await?;
        Ok(response.value_or_zero())
    }

// GetSysConfig - fetch sys config for a remote node.
    pub async fn get_sys_config(&self, ctx: &grid::Ctx) -> Result<admin_types::SysConfig> {
        let sent = Timestamp::now();
        let connection = (self.grid_conn)();
        let response = GET_SYS_CONFIG_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss()).await;
        let mut info = match &response {
            Ok(response) => response.value_or_zero(),
            Err(_) => admin_types::SysConfig::default(),
        };
        // if ti, ok := info.Config["time-info"].(admin_types.TimeInfo); ok {
        if let Some(value) = info.config.get_mut("time-info")
            && let Ok(mut ti) = serde_json::from_value::<admin_types::TimeInfo>(value.clone()) {
                let runtime = sent.elapsed().as_millis() as i32;
                ti.roundtrip_duration = runtime;
                if let Ok(nv) = serde_json::to_value(&ti) {
                    *value = nv;
                }
            }
        response.map(|_| info)
    }

// GetSysErrors - fetch sys errors for a remote node.
    pub async fn get_sys_errors(&self, ctx: &grid::Ctx) -> Result<admin_types::SysErrors> {
        let connection = (self.grid_conn)();
        let response = GET_SYS_ERRORS_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss()).await?;
        Ok(response.value_or_zero())
    }

// GetMemInfo - fetch memory information for a remote node.
    pub async fn get_mem_info(&self, ctx: &grid::Ctx) -> Result<admin_types::MemInfo> {
        let connection = (self.grid_conn)();
        let response = GET_MEM_INFO_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss()).await?;
        Ok(response.value_or_zero())
    }

// GetProcInfo - fetch s3.lite process information for a remote node.
    pub async fn get_proc_info(&self, ctx: &grid::Ctx) -> Result<admin_types::ProcInfo> {
        let connection = (self.grid_conn)();
        let response = GET_PROC_INFO_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss()).await?;
        Ok(response.value_or_zero())
    }

// StartProfiling - Issues profiling command on the peer node.
    pub async fn start_profiling(&self, ctx: &grid::Ctx, profiler: &str) -> Result<()> {
        let mut values = url::Values::default();
        values.set(PEER_REST_PROFILER, profiler);
        let resp_body = self.call_with_context(ctx, PEER_REST_METHOD_START_PROFILING, PeerRequest::query(values)).await?;
        xhttp::drain_body(Some(resp_body));
        Ok(())
    }

// DownloadProfileData - download profiled data from a remote node.
    pub async fn download_profile_data(&self, ctx: &grid::Ctx) -> Result<HashMap<String, Vec<u8>>> {
        let mut resp_body = self.call_with_context(ctx, PEER_REST_METHOD_DOWNLOAD_PROFILING_DATA, PeerRequest::empty()).await?;
        let data = gob::new_decoder(&mut *resp_body).decode_value::<HashMap<String, Vec<u8>>>();
        xhttp::drain_body(Some(resp_body));
        data
    }

// GetBucketStats - load bucket statistics
    pub async fn get_bucket_stats(&self, ctx: &grid::Ctx, bucket: &str) -> Result<BucketStats> {
        let connection = (self.grid_conn)();
        let response = GET_BUCKET_STATS_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss_with(HashMap::from([
            (PEER_REST_BUCKET.to_string(), bucket.to_string()),
        ]))).await?;
        Ok(response)
    }

// GetAllBucketStats - load replication stats for all buckets
    pub async fn get_all_bucket_stats(&self, ctx: &grid::Ctx) -> Result<BucketStatsMap> {
        let connection = (self.grid_conn)();
        let response = GET_ALL_BUCKET_STATS_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss()).await?;
        Ok(response)
    }

// LoadBucketMetadata - load bucket metadata
    pub async fn load_bucket_metadata(&self, ctx: &grid::Ctx, bucket: &str) -> Result<()> {
        let connection = (self.grid_conn)();
        LOAD_BUCKET_METADATA_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss_with(HashMap::from([
            (PEER_REST_BUCKET.to_string(), bucket.to_string()),
        ]))).await?;
        Ok(())
    }

// DeleteBucketMetadata - Delete bucket metadata
    pub async fn delete_bucket_metadata(&self, ctx: &grid::Ctx, bucket: &str) -> Result<()> {
        let connection = (self.grid_conn)();
        DELETE_BUCKET_METADATA_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss_with(HashMap::from([
            (PEER_REST_BUCKET.to_string(), bucket.to_string()),
        ]))).await?;
        Ok(())
    }

// DeletePolicy - delete a specific canned policy.
    pub async fn delete_policy(&self, ctx: &grid::Ctx, policy_name: &str) -> Result<()> {
        let connection = (self.grid_conn)();
        DELETE_POLICY_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss_with(HashMap::from([
            (PEER_REST_POLICY.to_string(), policy_name.to_string()),
        ]))).await?;
        Ok(())
    }

// LoadPolicy - reload a specific canned policy.
    pub async fn load_policy(&self, ctx: &grid::Ctx, policy_name: &str) -> Result<()> {
        let connection = (self.grid_conn)();
        LOAD_POLICY_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss_with(HashMap::from([
            (PEER_REST_POLICY.to_string(), policy_name.to_string()),
        ]))).await?;
        Ok(())
    }

// LoadPolicyMapping - reload a specific policy mapping
    pub async fn load_policy_mapping(&self, ctx: &grid::Ctx, user_or_group: &str, user_type: IAMUserType, is_group: bool) -> Result<()> {
        let connection = (self.grid_conn)();
        LOAD_POLICY_MAPPING_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss_with(HashMap::from([
            (PEER_REST_USER_OR_GROUP.to_string(), user_or_group.to_string()),
            (PEER_REST_USER_TYPE.to_string(), (user_type as isize).to_string()),
            (PEER_REST_IS_GROUP.to_string(), is_group.to_string()),
        ]))).await?;
        Ok(())
    }

// DeleteUser - delete a specific user.
    pub async fn delete_user(&self, ctx: &grid::Ctx, access_key: &str) -> Result<()> {
        let connection = (self.grid_conn)();
        DELETE_USER_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss_with(HashMap::from([
            (PEER_REST_USER.to_string(), access_key.to_string()),
        ]))).await?;
        Ok(())
    }

// DeleteServiceAccount - delete a specific service account.
    pub async fn delete_service_account(&self, ctx: &grid::Ctx, access_key: &str) -> Result<()> {
        let connection = (self.grid_conn)();
        DELETE_SVC_ACT_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss_with(HashMap::from([
            (PEER_REST_USER.to_string(), access_key.to_string()),
        ]))).await?;
        Ok(())
    }

// LoadUser - reload a specific user.
    pub async fn load_user_by_access_key(&self, ctx: &grid::Ctx, access_key: &str, temp: bool) -> Result<()> {
        let connection = (self.grid_conn)();
        LOAD_USER_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss_with(HashMap::from([
            (PEER_REST_USER.to_string(), access_key.to_string()),
            (PEER_REST_USER_TEMP.to_string(), temp.to_string()),
        ]))).await?;
        Ok(())
    }
}
