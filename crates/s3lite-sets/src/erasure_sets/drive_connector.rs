use crate::prelude::*;
use crate::*;
use crate::erasure_sets::erasure_sets::ErasureSets;
use crate::erasure_sets::disk_hash::{connect_endpoint, find_disk_index};

// Connects an endpoint again and puts its drive at its position in the set topology.
pub(super) struct DriveConnector {
    pub(super) erasure_sets: Arc<ErasureSets>,
    pub(super) endpoint: Endpoint,
    // Whether a failure to connect is reported.
    pub(super) log: bool,
}

impl DriveConnector {
pub(super) async fn connect(self) {
        let deps = &self.erasure_sets.deps;
        let (disk, format) = match connect_endpoint(self.endpoint.clone(), deps.engine.as_ref()).await {
            Ok(connected) => connected,
            Err(error) => {
                self.report_failure(&error);
                return;
            }
        };
        if disk.is_local() && disk.healing().is_some_and(|tracker| !tracker.finished) {
            deps.heal.background_heal_state().push_heal_local_disks(&[disk.endpoint()]);
        }
        self.place(disk, &format);
    }

fn report_failure(&self, error: &Error) {
        let deps = &self.erasure_sets.deps;
        let unformatted = s3lite_errkit::has(error, &StorageError::UnformattedDisk) || error.chain().any(|cause| cause.to_string() == StorageError::UnformattedDisk.to_string());
        if self.endpoint.is_local && unformatted {
            deps.heal.background_heal_state().push_heal_local_disks(&[self.endpoint.clone()]);
        } else if !s3lite_errkit::has(error, &StorageError::DriveIsRoot) && self.log {
            print_endpoint_error(deps.host, &self.endpoint, error, true);
        }
    }

// Puts the drive at the position its format says, unless another drive holds that position.
    fn place(&self, disk: Arc<dyn StorageAPI>, format: &FormatErasureV3) {
        let erasure_sets = &self.erasure_sets;
        let _mu = erasure_sets.erasure_disks_mu.write();
        let (set_index, disk_index) = match find_disk_index(&erasure_sets.format, format) {
            Ok((set_index, disk_index)) => (set_index as usize, disk_index as usize),
            Err(error) => {
                self.refuse(&disk, &error);
                return;
            }
        };

        let mut erasure_disks = erasure_sets.erasure_disks.write();
        if let Some(current_disk) = erasure_disks[set_index][disk_index].clone() {
            if current_disk.endpoint() != disk.endpoint() { // !reflect.DeepEqual
                let error = anyhow!("Detected unexpected drive ordering refusing to use the drive: expecting {}, found {}, refusing to use the drive",
                    current_disk.endpoint(), disk.endpoint());
                self.refuse(&disk, &error);
                return;
            }
            let _ = current_disk.close(); // Go ignores the returned error
        }

        disk.set_disk_id(&format.erasure.this);
        erasure_disks[set_index][disk_index] = Some(disk.clone());

        if disk.is_local() {
            let dist = erasure_sets.deps.node.is_dist_erasure();
            erasure_sets.deps.drives.register(DrivePos { pool: erasure_sets.pool_index, set: set_index, drive: disk_index }, &disk, dist);
        }
    }

fn refuse(&self, disk: &Arc<dyn StorageAPI>, error: &Error) {
        print_endpoint_error(self.erasure_sets.deps.host, &self.endpoint, error, false);
        let _ = disk.close(); // Go ignores the returned error
    }
}
