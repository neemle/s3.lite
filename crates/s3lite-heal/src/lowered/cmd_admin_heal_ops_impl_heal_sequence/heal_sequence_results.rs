use s3lite_admin_types as admin_types;
use crate::cmd::{
    HEAL_UNCONSUMED_TIMEOUT, HealOpsError, HealResult, HealSequence,
    MAX_UNCONSUMED_HEAL_RESULT_ITEMS, errors_is_,
};
use std::time::Duration;
use anyhow::Result;
use s3lite_types::cmd::StorageError;
use tokio::sync::mpsc;
use crate::lowered::cmd_admin_heal_ops_impl_heal_sequence::count_ok::count_ok_drives;

impl HealSequence {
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
}
