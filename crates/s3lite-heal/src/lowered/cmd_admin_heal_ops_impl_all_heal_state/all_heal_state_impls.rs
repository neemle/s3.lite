use s3lite_admin_types as admin_types;
use s3lite_service_core::cmd::HostPorts;
use crate::cmd::{
    AllHealState, BG_HEALING_UUID, ErrorCodeMapExt, HEAL_FINISHED_STATUS,
    HealSequenceStatus, KEEP_HEAL_SEQ_STATE_DURATION, NO_ERROR, bug_log_if, has_prefix,
    to_admin_api_err, to_admin_api_err_code,
};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_kernel::domain::kernel::pathjoin::{get_key_separator, path_join};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_types::reloc::api_errors::{
    APIError, APIErrorCode, ERROR_CODES, ERR_HEAL_ALREADY_RUNNING, ERR_HEAL_INVALID_CLIENT_TOKEN,
    ERR_HEAL_OVERLAPPING_PATHS, ERR_INTERNAL_ERROR, ERR_NONE,
};
use std::sync::Arc;
use std::time::Duration;
use s3lite_types::cmd::{Endpoint, Endpoints, get_proxy_endpoint_local_index};
use anyhow::Error;
use std::collections::HashMap;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_ctx::Ctx;
use crate::lowered::cmd_admin_heal_ops_impl_all_heal_state::heal_launch_response::HealLaunchResponse;
use crate::lowered::cmd_admin_heal_ops_impl_all_heal_state::heal_sequence::HealSequence;

impl AllHealState {
// getLocalHealingDisks returns local healing disks indexed by endpoint.
    pub fn get_local_healing_disks(&self) -> HashMap<String, admin_types::HealingDisk> {
        let ahs = self.rw_mutex.read();
        let mut destination: HashMap<String, admin_types::HealingDisk> = HashMap::with_capacity(ahs.heal_status.len());
        for (_, value) in ahs.heal_status.iter() {
            destination.insert(value.endpoint.clone(), value.to_healing_disk());
        }

        destination
    }

// getHealLocalDiskEndpoints() returns the list of disks that need
    // to be healed but there is no healing routine in progress on them.
    pub fn get_heal_local_disk_endpoints(&self) -> Endpoints {
        let ahs = self.rw_mutex.read();

        let mut endpoints: Endpoints = Default::default();
        for (endpoint, healing) in ahs.heal_local_disks.iter() {
            if !*healing {
                endpoints.push(endpoint.clone());
            }
        }
        endpoints
    }

// Set, in the memory, the state of the disk as currently healing or not
    pub fn set_disk_healing_status(&self, ep: Endpoint, healing: bool) {
        let mut ahs = self.rw_mutex.write();

        ahs.heal_local_disks.insert(ep, healing);
    }

pub fn push_heal_local_disks(&self, heal_local_disks: &[Endpoint]) {
        let mut ahs = self.rw_mutex.write();

        for ep in heal_local_disks {
            ahs.heal_local_disks.insert(ep.clone(), false);
        }
    }

pub async fn periodic_heal_seqs_clean(&self, ctx: Ctx) {
        // Launch clean-up routine to remove this heal sequence (after
        // it ends) from the global state after timeout has elapsed.
        let periodic_timer = tokio::time::sleep(Duration::from_secs(60 * 5));
        tokio::pin!(periodic_timer);

        loop {
            tokio::select! {
                _ = &mut periodic_timer => {
                    let now = utc_now();
                    {
                        let mut ahs = self.rw_mutex.write();
                        let paths: Vec<String> = ahs.heal_seq_map.keys().cloned().collect();
                        for path in paths {
                            let candidate = &ahs.heal_seq_map[&path];
                            if candidate.has_ended() && candidate.end_time().unwrap() + chrono::Duration::from_std(KEEP_HEAL_SEQ_STATE_DURATION).unwrap() < now {
                                ahs.heal_seq_map.remove(&path);
                            }
                        }
                    }

                    periodic_timer.as_mut().reset(tokio::time::Instant::now() + Duration::from_secs(60 * 5));
                }
                _ = ctx.cancelled() => {
                    // server could be restarting - need
                    // to exit immediately
                    return;
                }
            }
        }
    }

// getHealSequenceByToken - Retrieve a heal sequence by token. The second
    // argument returns if a heal sequence actually exists.
    pub fn get_heal_sequence_by_token(&self, token: &str) -> (Option<Arc<HealSequence>>, bool) {
        let ahs = self.rw_mutex.read();
        for (_, heal_seq) in ahs.heal_seq_map.iter() {
            if heal_seq.client_token == token {
                return (Some(heal_seq.clone()), true);
            }
        }
        (None, false)
    }

// getHealSequence - Retrieve a heal sequence by path. The second
    // argument returns if a heal sequence actually exists.
    pub fn get_heal_sequence(&self, path: &str) -> (Option<Arc<HealSequence>>, bool) {
        let ahs = self.rw_mutex.read();
        let found = ahs.heal_seq_map.get(path).cloned();
        let exists = found.is_some();
        (found, exists)
    }

// The client token a client of a heal sequence presents: in a distributed setup it names the node that runs the sequence.
    pub(crate) fn client_token_for(runtime: HostPorts<'_>, sequence: &HealSequence) -> String {
        if runtime.node.is_dist_erasure() {
            return format!("{}{}{}", sequence.client_token, get_key_separator(), get_proxy_endpoint_local_index(&runtime.node.proxy_endpoints()));
        }
        sequence.client_token.clone()
    }

pub async fn stop_heal_sequence(&self, runtime: HostPorts<'_>, path: &str) -> (Vec<u8>, APIError) {
        let stopped = match self.get_heal_sequence(path).0 {
            None => admin_types::HealStopSuccess {
                client_token: "unknown".to_string(),
                start_time: utc_now(),
                ..Default::default()
            },
            Some(sequence) => {
                let stopped = admin_types::HealStopSuccess {
                    client_token: Self::client_token_for(runtime, &sequence),
                    client_address: sequence.client_address.clone(),
                    start_time: sequence.start_time,
                    ..Default::default()
                };

                sequence.stop();
                while !sequence.has_ended() {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                // Heal sequence explicitly stopped, remove it.
                self.rw_mutex.write().heal_seq_map.remove(path);
                stopped
            }
        };

        match serde_json::to_vec(&stopped) {
            Ok(bytes) => (bytes, NO_ERROR.clone()),
            Err(err) => (Vec::new(), to_admin_api_err(&GLOBAL_CONTEXT, anyhow::Error::from(err))),
        }
    }

// Stops the sequence that a force-start replaces; the answer to give when that failed.
    pub(crate) async fn stop_for_force_start(&self, runtime: HostPorts<'_>, sequence: &HealSequence) -> Option<HealLaunchResponse> {
        let (_, api_err) = self.stop_heal_sequence(runtime, &path_join(&[&sequence.bucket, &sequence.object])).await;
        (!api_err.code.is_empty()).then(|| (Vec::new(), api_err, String::new()))
    }

// The answer to give when a sequence is already running on the path of the new one.
    pub(crate) fn refusal_if_running(&self, sequence: &HealSequence) -> Option<HealLaunchResponse> {
        let (running, _) = self.get_heal_sequence(&path_join(&[&sequence.bucket, &sequence.object]));
        running.filter(|running| !running.has_ended())?;
        let message = "Heal is already running on the given path ".to_string() +
            "(use force-start option to stop and start afresh). " +
            &format!("The heal was started by IP {} at {}, token is {}",
                sequence.client_address, sequence.start_time.to_http_date(), sequence.client_token);
        Some((Vec::new(), ERROR_CODES.to_api_err(ERR_HEAL_ALREADY_RUNNING), message))
    }

// Adds the sequence to the state; the answer to give when its path overlaps with a running sequence.
    pub fn register(&self, sequence: &Arc<HealSequence>) -> Option<HealLaunchResponse> {
        let mut state = self.rw_mutex.write();

        // Check if new heal sequence to be started overlaps with any
        // existing, running sequence
        let new_path = path_join(&[&sequence.bucket, &sequence.object]);
        let overlapping = state.heal_seq_map.iter().find(|(path, existing)| !existing.has_ended() && (has_prefix(path, &new_path) || has_prefix(&new_path, path)));
        if let Some((path, _)) = overlapping {
            let message = "The provided heal sequence path overlaps with an existing ".to_string() + &format!("heal path: {path}");
            return Some((Vec::new(), ERROR_CODES.to_api_err(ERR_HEAL_OVERLAPPING_PATHS), message));
        }

        // Add heal state and start sequence
        state.heal_seq_map.insert(new_path, sequence.clone());
        None
    }

// LaunchNewHealSequence - launches a background routine that performs
    // healing according to the healSequence argument. For each heal
    // sequence, state is stored in the `globalAllHealState`, which is a
    // map of the heal path to `healSequence` which holds state about the
    // heal sequence.
    //
    // Heal results are persisted in server memory for
    // `keepHealSeqStateDuration`. This function also launches a
    // background routine to clean up heal results after the
    // aforementioned duration.
    pub async fn launch_new_heal_sequence(&self, runtime: HostPorts<'_>, sequence: Arc<HealSequence>, obj_api: Arc<dyn ObjectLayer>) -> HealLaunchResponse {
        let refusal = if sequence.force_started {
            self.stop_for_force_start(runtime, &sequence).await
        } else {
            self.refusal_if_running(&sequence)
        };
        if let Some(refusal) = refusal.or_else(|| self.register(&sequence)) {
            return refusal;
        }

        let client_token = Self::client_token_for(runtime, &sequence);

        // For background heal do nothing, do not spawn an unnecessary goroutine.
        if sequence.client_token != BG_HEALING_UUID {
            // Launch top-level background heal go-routine
            let sequence = sequence.clone();
            tokio::spawn(async move { sequence.heal_sequence_start(obj_api).await });
        }

        match serde_json::to_vec(&admin_types::HealStartSuccess {
            client_token,
            client_address: sequence.client_address.clone(),
            start_time: sequence.start_time,
            ..Default::default()
        }) {
            Ok(bytes) => (bytes, NO_ERROR.clone(), String::new()),
            Err(err) => {
                let err: Error = err.into();
                bug_log_if(&sequence.ctx, &err, &[]);
                (Vec::new(), to_admin_api_err(&sequence.ctx, err), String::new())
            }
        }
    }

// PopHealStatusJSON - Called by heal-status API. It fetches the heal
    // status results from global state and returns its JSON
    // representation. The clientToken helps ensure there aren't
    // conflicting clients fetching status.
    pub fn pop_heal_status_json(&self, hpath: &str, client_token: &str) -> (Vec<u8>, APIErrorCode) {
        // fetch heal state for given path
        let Some(sequence) = self.get_heal_sequence(hpath).0 else {
            // heal sequence doesn't exist, must have finished.
            return match serde_json::to_vec(&HealSequenceStatus {
                summary: HEAL_FINISHED_STATUS.to_string(),
                ..Default::default()
            }) {
                Ok(bytes) => (bytes, ERR_NONE),
                Err(err) => (Vec::new(), to_admin_api_err_code(&GLOBAL_CONTEXT, &err.into())),
            };
        };

        // Check if client-token is valid
        if client_token != sequence.client_token {
            return (Vec::new(), ERR_HEAL_INVALID_CLIENT_TOKEN);
        }

        // Take lock to access and update the heal-sequence
        let mut state = sequence.mutex.write();

        // the index of the most recently available heal result record.
        let latest_result_index = state.current_status.items.last().map(|item| item.result_index);
        if let Some(result_index) = latest_result_index {
            state.last_sent_result_index = result_index;
        }

        let status_json = serde_json::to_vec(&state.current_status);
        state.current_status.items = Vec::new();

        match status_json {
            Ok(bytes) => (bytes, ERR_NONE),
            Err(err) => {
                bug_log_if(&sequence.ctx, anyhow::Error::from(err), &[]);
                (Vec::new(), ERR_INTERNAL_ERROR)
            }
        }
    }
}
