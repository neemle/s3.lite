//! Items lowered out of `cmd/metacache_set/part_03_impl_erasure_objects` so that the crates form a DAG (services split, phase A).



use s3lite_ports::ports::storage::StorageAPI;
use std::sync::Arc;
use s3lite_types::cmd::DiskInfo;
use std::collections::HashMap;
// getListQuorum interprets list quorum values and returns appropriate
// acceptable quorum expected for list operations
pub fn get_list_quorum(quorum: &str, drive_count: i32) -> i32 {
    match quorum {
        "disk" => 1,
        "reduced" => 2,
        "optimal" => (drive_count + 1) / 2,
        "auto" => -1,
        // defaults to 'strict'
        _ => drive_count,
    }
}

// The value reported by most of the drives (the larger one among equally many), 0 when fewer than `read_quorum` drives
// agree on it.
pub fn common_value(values: impl Iterator<Item = u64>, read_quorum: i32) -> u64 {
    let mut occurrences: HashMap<u64, i32> = HashMap::new();
    for value in values {
        *occurrences.entry(value).or_insert(0) += 1;
    }
    let mut common_count: u64 = 0;
    let mut max_count: i32 = 0;
    for (ops, count) in occurrences {
        if max_count < count && common_count < ops {
            max_count = count;
            common_count = ops;
        }
    }
    if max_count < read_quorum {
        return 0;
    }
    common_count
}

pub fn calc_common_writes_deletes(infos: &[DiskInfo], read_quorum: i32) -> (u64, u64) {
    let common_write = common_value(infos.iter().map(|info| info.metrics.total_writes), read_quorum);
    let common_delete = common_value(infos.iter().map(|info| info.metrics.total_deletes), read_quorum);
    (common_write, common_delete)
}

pub fn total_mutations(info: &DiskInfo) -> u64 {
    info.metrics.total_deletes + info.metrics.total_writes
}

pub fn calc_common_counter(infos: &[DiskInfo], read_quorum: i32) -> u64 {
    common_value(infos.iter().filter(|info| info.error.is_empty()).map(total_mutations), read_quorum)
}

pub fn get_quorum_disk_infos(disks: &[Option<Arc<dyn StorageAPI>>], infos: &[DiskInfo], read_quorum: i32) -> (Vec<Option<Arc<dyn StorageAPI>>>, Vec<DiskInfo>) {
    let common_mutations = calc_common_counter(infos, read_quorum);
    let mut quorum_disks: Vec<Option<Arc<dyn StorageAPI>>> = Vec::new();
    let mut quorum_infos: Vec<DiskInfo> = Vec::new();
    for (info, disk) in infos.iter().zip(disks) {
        if total_mutations(info) >= common_mutations {
            quorum_disks.push(disk.clone());
            quorum_infos.push(info.clone());
        }
    }

    (quorum_disks, quorum_infos)
}

pub fn get_quorum_disks(disks: &[Option<Arc<dyn StorageAPI>>], infos: &[DiskInfo], read_quorum: i32) -> Vec<Option<Arc<dyn StorageAPI>>> {
    let (quorum_disks, _) = get_quorum_disk_infos(disks, infos, read_quorum);
    quorum_disks
}
