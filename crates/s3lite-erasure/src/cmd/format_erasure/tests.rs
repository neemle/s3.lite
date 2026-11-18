use super::part_02_load_format_erasure::host_warnings;

fn drives(hosts: &[&str]) -> Vec<(String, String)> {
    hosts.iter().enumerate().map(|(index, host)| (host.to_string(), format!("drive-{index}"))).collect()
}

#[test]
fn a_set_within_the_limit_has_nothing_to_warn_about() {
    assert!(host_warnings(0, 2, &drives(&["a", "a", "b", "b"])).is_empty());
}

#[test]
fn one_host_with_too_many_drives_gets_a_warning_and_the_local_host_has_a_name() {
    let lines = host_warnings(0, 2, &drives(&["", "", ""]));
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("Host local has more than 2 drives of set"), "{lines:?}");
}

#[test]
fn a_crowded_host_among_several_is_preceded_by_the_drives_of_the_set() {
    let lines = host_warnings(1, 1, &drives(&["a", "a", "b"]));
    assert_eq!(lines.len(), 5, "{lines:?}");
    assert_eq!(lines[0], " * Set 2:");
    assert_eq!(lines[1..4], ["   - Drive: drive-0", "   - Drive: drive-1", "   - Drive: drive-2"]);
    assert!(lines[4].contains("Host a has more than 1 drives of set"), "{lines:?}");
}
