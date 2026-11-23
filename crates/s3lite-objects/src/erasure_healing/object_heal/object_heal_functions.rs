use crate::erasure_healing::object_heal::disk_list::DiskList;

pub(super) fn describe_disks(disks: &DiskList) -> String {
    format!("[{}]", disks.iter().map(|disk| disk.as_ref().map_or("<nil>".to_string(), |disk| disk.string())).collect::<Vec<_>>().join(" "))
}

pub(super) fn describe_distribution(distribution: &[usize]) -> String {
    format!("[{}]", distribution.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" "))
}
