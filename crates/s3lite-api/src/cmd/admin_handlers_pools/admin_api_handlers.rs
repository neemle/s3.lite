use crate::cmd::*;
use crate::prelude::*;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult};
use crate::pkg::{env, policy};
use axum::response::Response;
use crate::cmd::admin_handlers_pools::pools_result::PoolsResult;

impl AdminAPIHandlers {
/// The erasure pools of the object layer for the pool calls: they are not served with the legacy argument style (no
    /// ellipses).
    fn erasure_pools<'a>(&self, call: &AdminCall, object_api: &'a Arc<dyn ObjectLayer>) -> PoolsResult<'a> {
        // Legacy args style such as non-ellipses style is not supported with this API.
        if self.host.node.endpoints().legacy() {
            return Err(call.fail(ERR_NOT_IMPLEMENTED));
        }
        Ok(pool_administration(object_api.as_ref()).expect("the object layer of the server is the erasure server pools"))
    }

/// The index of the pool a call names: `pool` is its index with `by-id=true`, else its command line argument.
    fn pool_index(&self, pool: &str, by_id: bool) -> i32 {
        let endpoints = self.host.node.endpoints();
        if !by_id {
            return endpoints.get_pool_idx(pool) as i32;
        }
        pool.parse::<i32>().ok().filter(|&i| i >= 0 && (i as usize) < endpoints.len()).unwrap_or(-1)
    }

/// The pool indices of the comma separated `pool` of a decommission call.
    fn decommission_indices(&self, call: &AdminCall, erasure_server_pools: &dyn PoolAdministrationHandle) -> std::result::Result<Vec<i32>, AdminErr> {
        let by_id = call.form("by-id") == "true";
        let invalid = || call.fail_err(&anyhow::Error::new(RequestError::InvalidArgument));
        call.form("pool").split(',').map(|pool| {
            // We didn't find any matching pools, invalid input
            let index = if by_id { pool.parse::<i32>().map_err(|_| invalid())? } else { self.host.node.endpoints().get_pool_idx(pool) as i32 };
            usize::try_from(index).ok().filter(|&i| i < erasure_server_pools.pool_count()).map(|_| index).ok_or_else(invalid)
        }).collect()
    }

// StartDecommission - POST /api/v1/pools/{pool}/decommission
    pub(crate) async fn start_decommission(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::DECOMMISSION_ADMIN_ACTION).await?;
        let z = self.erasure_pools(&call, &object_api)?;
        if z.pool_count() == 1 {
            return Err(call.fail(ERR_NOT_IMPLEMENTED));
        }
        if z.is_decommission_running() {
            return Err(call.fail_err(&anyhow::Error::new(PoolOpError::DecommissionAlreadyRunning)));
        }
        if z.is_rebalance_started(&call.ctx).await {
            return Err(call.fail(ERR_ADMIN_REBALANCE_ALREADY_STARTED));
        }
        let pool_indices = self.decommission_indices(&call, z)?;
        let decom_ep = self.host.node.endpoints()[pool_indices[0] as usize].endpoints[0].clone();
        if let Some(proxied) = self.proxy_decommission(&call, &decom_ep).await {
            return Ok(proxied);
        }
        z.decommission(&call.ctx, &pool_indices).await.map_err(|err| call.fail_err(&err))?;
        call.ok()
    }

// CancelDecommission - DELETE /api/v1/pools/{pool}/decommission
    pub(crate) async fn cancel_decommission(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::DECOMMISSION_ADMIN_ACTION).await?;
        let pools = self.erasure_pools(&call, &object_api)?;
        let index = self.pool_index(&call.form("pool"), call.form("by-id") == "true");
        if index == -1 {
            // We didn't find any matching pools, invalid input
            return Err(call.fail_err(&anyhow::Error::new(RequestError::InvalidArgument)));
        }
        let decom_ep = self.host.node.endpoints()[index as usize].endpoints[0].clone();
        if let Some(proxied) = self.proxy_decommission(&call, &decom_ep).await {
            return Ok(proxied);
        }
        pools.decommission_cancel(&call.ctx, index).await.map_err(|err| call.fail_err(&err))?;
        call.ok()
    }

// StatusPool - GET /api/v1/pools/{pool}
    pub(crate) async fn status_pool(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth([policy::SERVER_INFO_ADMIN_ACTION, policy::DECOMMISSION_ADMIN_ACTION]).await?;
        let pools = self.erasure_pools(&call, &object_api)?;
        let pool = call.form("pool");
        let index = self.pool_index(&pool, call.form("by-id") == "true");
        if index == -1 {
            // We didn't find any matching pools, invalid input
            let mut api_err = to_admin_api_err(&call.ctx, anyhow::Error::new(RequestError::InvalidArgument));
            api_err.description = format!("specified pool '{}' not found, please specify a valid pool", pool);
            return Err(call.fail_api(api_err));
        }
        // The index names a pool: the status of a pool that exists is always there.
        call.ok_json(&pools.status(&call.ctx, index).await.expect("the status of a pool"))
    }

// ListPools - GET /api/v1/pools
    pub(crate) async fn list_pools(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth([policy::SERVER_INFO_ADMIN_ACTION, policy::DECOMMISSION_ADMIN_ACTION]).await?;
        let pools = self.erasure_pools(&call, &object_api)?;
        let n_pools = self.host.node.endpoints().len();
        let mut pools_status: Vec<PoolStatus> = Vec::with_capacity(n_pools);
        for index in 0..n_pools {
            pools_status.push(pools.status(&call.ctx, index as i32).await.expect("the status of a pool"));
        }
        call.ok_json(&pools_status)
    }

/// Hands a decommission call to the node that runs the decommission of the pool, when that is another node.
    pub(crate) async fn proxy_decommission(&self, call: &AdminCall, default_end_point: &Endpoint) -> Option<Response> {
        let host = env::get_value("_S3LITE_DECOM_ENDPOINT_HOST", &default_end_point.host);
        if host.is_empty() {
            return None;
        }
        call.proxy_to_host(&host).await
    }
}

impl AdminAPIHandlers {
/// The pool calls of rebalance are coordinated from the first pool's first node: hands the call to it when that is
    /// another node.
    async fn proxy_to_rebalance_node(&self, call: &AdminCall) -> Option<Response> {
        let endpoint = self.host.node.endpoints()[0].endpoints[0].clone();
        if endpoint.is_local {
            return None;
        }
        call.proxy_to_host(&endpoint.host).await
    }

// RebalanceStart - POST /api/v1/rebalance
    pub(crate) async fn rebalance_start(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::REBALANCE_ADMIN_ACTION).await?;
        // NB rebalance-start admin API is always coordinated from first pool's
        // first node. The following is required to serialize (the effects of)
        // concurrent rebalance-start commands.
        if let Some(proxied) = self.proxy_to_rebalance_node(&call).await {
            return Ok(proxied);
        }
        let pools = pool_administration(object_api.as_ref()).filter(|pools| pools.pool_count() > 1).ok_or_else(|| call.fail(ERR_NOT_IMPLEMENTED))?;
        if pools.is_decommission_running() {
            return Err(call.fail_err(&anyhow::Error::new(PoolOpError::RebalanceDecommissionAlreadyRunning)));
        }
        if pools.is_rebalance_started(&call.ctx).await {
            return Err(call.fail(ERR_ADMIN_REBALANCE_ALREADY_STARTED));
        }
        let bucket_infos = object_api.list_buckets(&call.ctx, BucketOptions::default()).await.map_err(|err| call.fail_s3(&err))?;
        let buckets: Vec<String> = bucket_infos.into_iter().map(|b_info| b_info.name).collect();
        let id = pools.init_rebalance_meta(&call.ctx, &buckets).await.map_err(|err| call.fail_s3(&err))?;
        // Rebalance routine is run on the first node of any pool participating in rebalance.
        pools.start_rebalance();
        // Notify peers to load rebalance.bin and start rebalance routine if they happen to be
        // participating pool's leader node
        self.app.notify.notification_sys.load_rebalance_meta(&call.ctx, true).await;
        call.ok_json(&serde_json::json!({ "id": id }))
    }

// RebalanceStatus - GET /api/v1/rebalance
    pub(crate) async fn rebalance_status(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::REBALANCE_ADMIN_ACTION).await?;
        // Proxy rebalance-status to first pool first node, so that users see a
        // consistent view of rebalance progress even though different rebalancing
        // pools may temporarily have out of date info on the others.
        if let Some(proxied) = self.proxy_to_rebalance_node(&call).await {
            return Ok(proxied);
        }
        // DEBT(DOS-104): the status report reads pool internals; it moves behind a pool report port
        match rebalance_status(&call.ctx, object_api.as_ref()).await {
            Ok(rs) => call.ok_json(&rs),
            Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => Err(call.fail(ERR_ADMIN_REBALANCE_NOT_STARTED)),
            Err(error) => {
                admin_log_if(&call.ctx, &anyhow!("failed to fetch rebalance status: {}", error), &[]);
                Err(call.fail_err(&error))
            }
        }
    }

// RebalanceStop - DELETE /api/v1/rebalance
    pub(crate) async fn rebalance_stop(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::REBALANCE_ADMIN_ACTION).await?;
        let pools = pool_administration(object_api.as_ref()).expect("the object layer of the server is the erasure server pools");
        // Cancel any ongoing rebalance operation
        self.app.notify.notification_sys.stop_rebalance(&call.ctx).await;
        if let Err(error) = pools.save_rebalance_stats(&GLOBAL_CONTEXT, 0, REBAL_SAVE_STOPPED_AT).await
            && !s3lite_errkit::has(&error, &PoolOpError::RebalanceNotStarted) {
                admin_log_if(&call.ctx, &error, &[]);
            }
        self.app.notify.notification_sys.load_rebalance_meta(&call.ctx, false).await;
        call.ok()
    }
}
