
// tierRefusesDeleteAll reports whether a version with these transition
// fields makes the purge refuse its key: any version that is not a free
// version and is transitioned, being transitioned, or restored. A free
// version only records a remote object for the tier cleanup.
pub fn tier_refuses_delete_all(is_free_version: bool, status: &str, tier: &str, remote: &str) -> bool {
    !is_free_version && (status != "" || tier != "" || remote != "")
}
