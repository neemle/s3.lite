//! Items lowered out of `cmd/admin_heal_ops/part_04_impl_heal_sequence` so that the crates form a DAG (services split, phase A).

use crate::heal_ports::HealSlots;
use s3lite_ports::ports::object::ObjectLayer;
use std::sync::Arc;
use crate::cmd::BG_HEALING_UUID;
use std::time::Duration;
use anyhow::Error;
use crate::cmd::HEAL_FINISHED_STATUS;
use crate::cmd::HEAL_RUNNING_STATUS;
use crate::cmd::HEAL_STOPPED_STATUS;
use crate::cmd::HEAL_UNCONSUMED_TIMEOUT;
use std::collections::HashMap;
use crate::cmd::HealOpsError;
use crate::cmd::HealResult;
use crate::cmd::HealSequence;
use crate::cmd::HealSource;
use crate::cmd::HealTask;
use crate::cmd::MAX_UNCONSUMED_HEAL_RESULT_ITEMS;
use anyhow::Result;
use s3lite_types::reloc::misc::SYS_CONFIG_PREFIX;
use s3lite_types::cmd::StorageError;
use crate::cmd::errors_is_;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_admin_types as admin_types;
use tokio::sync::mpsc;

impl HealSequence {
    // getScannedItemsCount - returns a count of all scanned items
    pub fn get_scanned_items_count(&self) -> i64 {
        let mut count: i64 = 0;
        let state = self.mutex.read();

        for (_, items) in state.scanned_items_map.iter() {
            count += *items;
        }
        count
    }

    // getScannedItemsMap - returns map of all scanned items against type
    pub fn get_scanned_items_map(&self) -> HashMap<admin_types::HealItemType, i64> {
        let state = self.mutex.read();

        // Make a copy before returning the value
        let mut ret_map: HashMap<admin_types::HealItemType, i64> = HashMap::with_capacity(state.scanned_items_map.len());
        ret_map.extend(state.scanned_items_map.iter().map(|(k, count)| (k.clone(), *count)));

        ret_map
    }

    // getHealedItemsMap - returns the map of all healed items against type
    pub fn get_healed_items_map(&self) -> HashMap<admin_types::HealItemType, i64> {
        let state = self.mutex.read();

        // Make a copy before returning the value
        let mut ret_map: HashMap<admin_types::HealItemType, i64> = HashMap::with_capacity(state.healed_items_map.len());
        ret_map.extend(state.healed_items_map.iter().map(|(k, count)| (k.clone(), *count)));

        ret_map
    }

    // getHealFailedItemsMap - returns map of all items where heal failed against
    // drive endpoint and status
    pub fn get_heal_failed_items_map(&self) -> HashMap<admin_types::HealItemType, i64> {
        let state = self.mutex.read();

        // Make a copy before returning the value
        let mut ret_map: HashMap<admin_types::HealItemType, i64> = HashMap::with_capacity(state.heal_failed_items_map.len());
        ret_map.extend(state.heal_failed_items_map.iter().map(|(k, count)| (k.clone(), *count)));

        ret_map
    }

    pub fn count_failed(&self, heal_type: admin_types::HealItemType) {
        let mut state = self.mutex.write();

        *state.heal_failed_items_map.entry(heal_type).or_insert(0) += 1;
        state.last_heal_activity = Some(utc_now());
    }

    pub fn count_scanned(&self, heal_type: admin_types::HealItemType) {
        let mut state = self.mutex.write();

        *state.scanned_items_map.entry(heal_type).or_insert(0) += 1;
        state.last_heal_activity = Some(utc_now());
    }

    pub fn count_healed(&self, heal_type: admin_types::HealItemType) {
        let mut state = self.mutex.write();

        *state.healed_items_map.entry(heal_type).or_insert(0) += 1;
        state.last_heal_activity = Some(utc_now());
    }

    // isQuitting - determines if the heal sequence is quitting (due to an
    // external signal)
    pub fn is_quitting(&self) -> bool {
        // select { case <-h.ctx.Done(): true; default: false }
        self.ctx.is_cancelled()
    }

    // check if the heal sequence has ended
    pub fn has_ended(&self) -> bool {
        let state = self.mutex.read();
        // background heal never ends
        if self.client_token == BG_HEALING_UUID {
            return false;
        }
        state.end_time.is_some()
    }

    // stops the heal sequence - safe to call multiple times.
    pub fn stop(&self) {
        (self.cancel_ctx).cancel();
    }

    // Appends the item to the results with the next result index; hands the item back when the results are full.
    pub(crate) fn try_push_heal_result_item(&self, mut item: admin_types::HealResultItem) -> std::result::Result<(), admin_types::HealResultItem> {
        let mut state = self.mutex.write();
        if state.current_status.items.len() == MAX_UNCONSUMED_HEAL_RESULT_ITEMS {
            return Err(item);
        }
        // Set the correct result index for the new result item
        let previous_index = state.current_status.items.last().map_or(state.last_sent_result_index, |last| last.result_index);
        item.result_index = 1 + previous_index;
        state.current_status.items.push(item);
        Ok(())
    }

    // pushHealResultItem - pushes a heal result item for consumption in
    // the heal-status API. It blocks if there are
    // maxUnconsumedHealResultItems. When it blocks, the heal sequence
    // routine is effectively paused - this happens when the server has
    // accumulated the maximum number of heal records per heal
    // sequence. When the client consumes further records, the heal
    // sequence automatically resumes. The return value indicates if the
    // operation succeeded.
    pub async fn push_heal_result_item(&self, item: admin_types::HealResultItem) -> Result<()> {
        // start a timer to keep an upper time limit to find an empty
        // slot to add the given heal result - if no slot is found it
        // means that the server is holding the maximum amount of
        // heal-results in memory and the client has not consumed it
        // for too long.
        let unconsumed_timer = tokio::time::sleep(HEAL_UNCONSUMED_TIMEOUT);
        tokio::pin!(unconsumed_timer);

        let mut pending = item;
        loop {
            match self.try_push_heal_result_item(pending) {
                Ok(()) => return Ok(()),
                Err(returned) => pending = returned,
            }

            // wait for a second, or quit if an external
            // stop signal is received or the
            // unconsumedTimer fires.
            tokio::select! {
                // Check after a second
                _ = tokio::time::sleep(Duration::from_secs(1)) => {
                    continue;
                }

                _ = self.ctx.cancelled() => {
                    // discard result and return.
                    return Err(anyhow::Error::new(HealOpsError::HealStopSignalled));
                }

                // Timeout if no results consumed for too long.
                _ = &mut unconsumed_timer => {
                    return Err(anyhow::Error::new(HealOpsError::HealIdleTimeout));
                }
            }
        }
    }

    // The traversal ended: record how it ended.
    pub(crate) fn record_traversal_end(&self, traversal_error: Option<Error>) {
        let mut state = self.mutex.write();
        state.end_time = Some(utc_now());
        // Heal traversal is complete.
        match traversal_error {
            None => {
                // heal traversal succeeded.
                state.current_status.summary = HEAL_FINISHED_STATUS.to_string();
            }
            Some(error) => {
                // heal traversal had an error.
                state.current_status.summary = HEAL_STOPPED_STATUS.to_string();
                state.current_status.failure_detail = error.to_string();
            }
        }
    }

    // The sequence was stopped from outside: it finishes, and the traversal's end signal is drained so the traversal
    // go-routine does not leak.
    pub(crate) fn finish_stopped(self: &Arc<Self>) {
        {
            let mut state = self.mutex.write();
            state.end_time = Some(utc_now());
            state.current_status.summary = HEAL_FINISHED_STATUS.to_string();
        }

        let sequence = self.clone();
        tokio::spawn(async move {
            // Eventually the traversal go-routine closes
            // the channel and returns, so this go-routine
            // itself will not leak.
            let mut receiver = sequence.traverse_and_heal_done_ch.rx.lock().await;
            let _ = receiver.recv().await;
        });
    }

    // healSequenceStart - this is the top-level background heal
    // routine. It launches another go-routine that actually traverses
    // on-disk data, checks and heals according to the selected
    // settings. This go-routine itself, (1) monitors the traversal
    // routine for completion, and (2) listens for external stop
    // signals. When either event happens, it sets the finish status for
    // the heal-sequence.
    pub async fn heal_sequence_start(self: Arc<Self>, obj_api: Arc<dyn ObjectLayer>) {
        // Set status as running
        {
            let mut state = self.mutex.write();
            state.current_status.summary = HEAL_RUNNING_STATUS.to_string();
            state.current_status.start_time = utc_now();
        }

        {
            let sequence = self.clone();
            tokio::spawn(async move { sequence.traverse_and_heal(obj_api).await });
        }

        let mut receiver = self.traverse_and_heal_done_ch.rx.lock().await;
        tokio::select! {
            outcome = receiver.recv() => {
                // err, ok := <-h.traverseAndHealDoneCh
                // a closed channel without a message cannot happen: the traversal sends its end before it closes
                self.record_traversal_end(outcome.flatten());
            }
            _ = self.ctx.cancelled() => self.finish_stopped(),
        }
    }

    // The task that heals the source; a source without options heals with the default settings and a normal scan.
    pub(crate) fn heal_task_for(&self, source: &HealSource) -> HealTask {
        let mut task = HealTask {
            bucket: source.bucket.clone(),
            object: source.object.clone(),
            version_id: source.version_id.clone(),
            opts: self.settings(),
            ..Default::default()
        };
        if let Some(options) = &source.opts {
            task.opts = options.clone();
        } else {
            task.opts.scan_mode = admin_types::HEAL_NORMAL_SCAN;
        }
        task
    }

    // Puts the task in the queue without waiting for room or for the result.
    pub(crate) fn try_queue_heal_task(&self, task: HealTask) {
        // Err: task queue is full, no more workers, we shall move on and heal later.
        let _ = self.heal.background_heal_routine().tasks.try_send(task);
    }

    // The heal result of a task becomes a result item for the client: failures and quorum loss are described in its detail.
    pub(crate) fn heal_result_item(result: HealResult, heal_type: admin_types::HealItemType) -> admin_types::HealResultItem {
        let mut item = result.result;
        item.type_ = heal_type;
        if let Some(error) = &result.err {
            item.detail = error.to_string();
        }
        if item.parity_blocks > 0 && item.data_blocks > 0 && item.data_blocks > item.parity_blocks {
            let drives_ok = count_ok_drives(&item.after.drives);
            if drives_ok < item.parity_blocks as i64 {
                item.detail = format!("quorum loss - expected {} minimum, got drive states in OK {}", item.parity_blocks, drives_ok);
            }
        }
        item
    }

    // The task was queued: wait for its response and report it.
    pub(crate) async fn report_heal_result(&self, heal_type: admin_types::HealItemType, mut response_receiver: mpsc::Receiver<HealResult>) -> Result<()> {
        tokio::select! {
            response = response_receiver.recv() => {
                let result = response.unwrap();
                if result.err.is_none() {
                    self.count_healed(heal_type.clone());
                } else {
                    self.count_failed(heal_type.clone());
                }
                if !self.report_progress {
                    if let Some(error) = &result.err
                        && errors_is_(error, &anyhow::Error::from(StorageError::SkipFile)) { // this is only sent usually by nopHeal
                            return Ok(());
                        }

                    // Report caller of any failure
                    return result.err.map_or(Ok(()), Err);
                }
                self.push_heal_result_item(Self::heal_result_item(result, heal_type)).await
            }
            _ = self.ctx.cancelled() => {
                Ok(())
            }
        }
    }

    pub async fn queue_heal_task(&self, source: HealSource, heal_type: admin_types::HealItemType) -> Result<()> {
        // Send heal request
        let mut task = self.heal_task_for(&source);

        self.count_scanned(heal_type.clone());

        if source.no_wait {
            self.try_queue_heal_task(task);
            // Don't wait for result
            return Ok(());
        }

        // respCh must be set to wait for result.
        // We make it size 1, so a result can always be written
        // even if we aren't listening.
        let (response_sender, response_receiver) = mpsc::channel::<HealResult>(1);
        task.resp_ch = Some(response_sender);
        let routine = self.heal.background_heal_routine();
        tokio::select! {
            _queued = routine.tasks.send(task) => {}
            _ = self.ctx.cancelled() => {
                return Ok(());
            }
        }

        // task queued, now wait for the response.
        self.report_heal_result(heal_type, response_receiver).await
    }

    pub(crate) async fn heal_disk_meta(self: &Arc<Self>, obj_api: Arc<dyn ObjectLayer>) -> Result<()> {
        // Start healing the config prefix.
        (self.heal_srv_sys_meta(obj_api, SYS_CONFIG_PREFIX))().await
    }

    pub async fn heal_items(self: &Arc<Self>, obj_api: Arc<dyn ObjectLayer>) -> Result<()> {
        if self.client_token == BG_HEALING_UUID {
            // For background heal do nothing.
            return Ok(());
        }

        if self.bucket.is_empty() { // heal internal meta only during a site-wide heal
            self.heal_disk_meta(obj_api.clone()).await?;
        }

        // Heal buckets and objects
        self.heal_buckets(obj_api).await
    }

    // traverseAndHeal - traverses on-disk data and performs healing
    // according to settings. At each "safe" point it also checks if an
    // external quit signal has been received and quits if so. Since the
    // healing traversal may be mutating on-disk data when an external
    // quit signal is received, this routine cannot quit immediately and
    // has to wait until a safe point is reached, such as between scanning
    // two objects.
    pub async fn traverse_and_heal(self: &Arc<Self>, obj_api: Arc<dyn ObjectLayer>) {
        let res = self.heal_items(obj_api).await;
        let sender = self.traverse_and_heal_done_ch.tx.lock().clone();
        if let Some(sender) = sender {
            let _ = sender.send(res.err()).await;
        }
        // xioutil.SafeClose(h.traverseAndHealDoneCh)
        self.traverse_and_heal_done_ch.tx.lock().take();
    }
}

// The number of drives that are in the OK state.
pub(crate) fn count_ok_drives(drives: &[admin_types::HealDriveInfo]) -> i64 {
    drives.iter().filter(|drive| drive.state == admin_types::DRIVE_STATE_OK).count() as i64
}
