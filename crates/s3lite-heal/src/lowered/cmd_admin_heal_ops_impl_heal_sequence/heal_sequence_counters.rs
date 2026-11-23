use s3lite_admin_types as admin_types;
use crate::cmd::HealSequence;
use std::collections::HashMap;

impl HealSequence {
    pub fn get_scanned_items_count(&self) -> i64 {
        let mut count: i64 = 0;
        let state = self.mutex.read();

        for (_, items) in state.scanned_items_map.iter() {
            count += *items;
        }
        count
    }

    pub fn get_scanned_items_map(&self) -> HashMap<admin_types::HealItemType, i64> {
        let state = self.mutex.read();

        // Make a copy before returning the value
        let mut ret_map: HashMap<admin_types::HealItemType, i64> = HashMap::with_capacity(state.scanned_items_map.len());
        ret_map.extend(state.scanned_items_map.iter().map(|(k, count)| (k.clone(), *count)));

        ret_map
    }

    pub fn get_healed_items_map(&self) -> HashMap<admin_types::HealItemType, i64> {
        let state = self.mutex.read();

        // Make a copy before returning the value
        let mut ret_map: HashMap<admin_types::HealItemType, i64> = HashMap::with_capacity(state.healed_items_map.len());
        ret_map.extend(state.healed_items_map.iter().map(|(k, count)| (k.clone(), *count)));

        ret_map
    }

    // drive endpoint and status
    pub fn get_heal_failed_items_map(&self) -> HashMap<admin_types::HealItemType, i64> {
        let state = self.mutex.read();

        // Make a copy before returning the value
        let mut ret_map: HashMap<admin_types::HealItemType, i64> = HashMap::with_capacity(state.heal_failed_items_map.len());
        ret_map.extend(state.heal_failed_items_map.iter().map(|(k, count)| (k.clone(), *count)));

        ret_map
    }
}
