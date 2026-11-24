use super::*;

#[test]
fn the_second_slash_of_a_path_is_found_only_when_there_is_one() {
    assert_eq!(find_second_index("a/b/c", "/"), 3);
    assert_eq!(find_second_index("a/b", "/"), -1, "one slash is not two");
    assert_eq!(find_second_index("abc", "/"), -1);
}

#[test]
fn a_path_is_split_after_its_first_or_its_second_slash() {
    assert_eq!(split_path("users/alice/identity.json", false), ("users/".to_string(), "alice/identity.json".to_string()));
    assert_eq!(split_path("users/alice/identity.json", true), ("users/alice/".to_string(), "identity.json".to_string()));
    assert_eq!(split_path("users/alice", true), ("users/alice".to_string(), String::new()));
    assert_eq!(split_path("alice", false), ("alice".to_string(), String::new()));
}

#[test]
fn a_name_with_an_ascii_component_that_is_too_long_cannot_be_stored_and_others_can() {
    let sys_dirs = SysDirs::standard();
    let name = |component: &str| format!("config/iam/users/{component}/identity.json");
    assert!(iam_config_name_unstorable(&name(&"a".repeat(300)), &sys_dirs));
    assert!(!iam_config_name_unstorable(&name("alice"), &sys_dirs));
    assert!(!iam_config_name_unstorable(&name(&"\u{e9}".repeat(200)), &sys_dirs), "a component of wide characters is stored by the drives that can");
    assert!(!iam_config_name_unstorable("", &sys_dirs), "a name that is no name is no stored name either");
}

#[test]
fn a_load_phase_is_logged_only_when_it_took_longer_than_the_threshold() {
    let asked = std::cell::Cell::new(0);
    let started = std::time::Instant::now();
    log_if_slow(Duration::from_secs(3600), started, |_| {
        asked.set(asked.get() + 1);
        String::new()
    });
    assert_eq!(asked.get(), 0);
    std::thread::sleep(Duration::from_millis(2));
    log_if_slow(Duration::ZERO, started, |seconds| {
        asked.set(asked.get() + 1);
        format!("took {seconds}")
    });
    assert_eq!(asked.get(), 1);
}
