use s3lite_heal::heal_ports::HealSlots;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::heal;
use s3lite_xl_storage::cmd::disk;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use std::sync::Arc;
use crate::cmd::BG_HEALING_UUID;
use std::collections::HashMap;
use crate::cmd::sort_disks;
use s3lite_ctx::Ctx;
use s3lite_admin_types as admin_types;
use s3lite_config::internal::config::storageclass;




// getLocalBackgroundHealStatus will return the heal status of the local node
pub async fn get_local_background_heal_status(heal: &HealState, ctx: &Ctx, object_layer: Option<Arc<dyn ObjectLayer>>) -> (admin_types::BgHealState, bool) {
    let Some(sequence) = heal.background_heal_state().get_heal_sequence_by_token(BG_HEALING_UUID).0 else {
        return (admin_types::BgHealState::default(), false);
    };

    let mut status = admin_types::BgHealState {
        scanned_items_count: sequence.get_scanned_items_count(),
        ..Default::default()
    };

    let Some(object_layer) = object_layer else {
        let healing = heal.background_heal_state().get_local_healing_disks();
        status.heal_disks.extend(healing.values().map(|disk| disk.endpoint.clone()));
        return (status, true);
    };

    let storage_info = object_layer.local_storage_info(ctx, true).await;

    let mut disks_by_set: HashMap<String, Vec<admin_types::Disk>> = HashMap::new();
    for disk in &storage_info.disks {
        let set_id = format!("{}-{}", disk.pool_index, disk.set_index);
        disks_by_set.entry(set_id).or_default().push(disk.clone());
    }

    for (set_id, disks) in &disks_by_set {
        status.heal_disks.extend(disks.iter().filter(|disk| disk.healing).map(|disk| disk.endpoint.clone()));
        status.sets.push(set_status(set_id, disks));
    }
    status.sets.sort_by(|left, right| left.id.cmp(&right.id));

    let backend_info = object_layer.backend_info();
    status.sc_parity = HashMap::new();
    status.sc_parity.insert(storageclass::STANDARD.to_string(), backend_info.standard_sc_parity as usize);
    status.sc_parity.insert(storageclass::RRS.to_string(), backend_info.rrsc_parity as usize);

    (status, true)
}

// The status of one erasure set from its drives, which are never empty.
fn set_status(set_id: &str, disks: &[admin_types::Disk]) -> admin_types::SetStatus {
    let mut status = admin_types::SetStatus {
        id: set_id.to_string(),
        set_index: disks[0].set_index,
        pool_index: disks[0].pool_index,
        ..Default::default()
    };
    for disk in disks {
        status.disks.push(disk.clone());
        if disk.healing {
            status.heal_status = "Healing".to_string();
            status.heal_priority = "high".to_string();
        }
    }
    sort_disks(&mut status.disks);
    status
}


