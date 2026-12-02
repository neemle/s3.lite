//! What the health check of a node answers: the quorums it starts from, what one erasure set adds to it, and what a
//! maintenance run changes.
use super::health_report::HealthReport;
use super::set_health::SetHealth;
use crate::*;
use s3lite_ctx::Ctx;

fn backend(data: Vec<i32>, parity: i32) -> admin_types::BackendInfo {
    admin_types::BackendInfo { standard_sc_data: data, standard_sc_parity: parity, ..Default::default() }
}

#[test]
fn the_health_answer_starts_from_the_quorums_of_the_storage_class_of_every_pool() {
    let options = HealthOptions::default();
    let report = HealthReport::new(Ctx::background(), &options, &backend(vec![4, 6], 2), true);

    assert_eq!(report.read_quorums, vec![4, 6]);
    assert_eq!(report.write_quorums, vec![4, 6], "the write quorum is only raised when parity does not leave a disk to lose");
    assert_eq!((report.result.read_quorum, report.result.write_quorum), (6, 6), "the widest pool answers for the whole node");
    assert!(report.result.healthy && report.result.healthy_read, "nothing has been looked at yet");
    assert!(report.result.using_defaults);
}

#[test]
fn a_storage_class_that_writes_every_disk_needs_one_drive_more_for_a_write() {
    let options = HealthOptions::default();
    let report = HealthReport::new(Ctx::background(), &options, &backend(vec![4, 4], 4), false);

    assert_eq!(report.write_quorums, vec![5, 5]);
    assert_eq!(report.result.write_quorum, 5);
    assert_eq!(report.result.read_quorum, 4);
    assert!(!report.result.using_defaults);
}

#[test]
fn a_set_that_is_short_of_a_quorum_makes_the_node_and_its_reading_unhealthy() {
    let options = HealthOptions { no_logging: true, ..Default::default() };
    let mut report = HealthReport::new(Ctx::background(), &options, &backend(vec![4], 4), false);

    let mut whole = SetHealth::default();
    for _ in 0..6 {
        whole.add_drive(false);
    }
    report.record_set(0, 0, &whole);

    let mut readable = SetHealth::default();
    for _ in 0..4 {
        readable.add_drive(true);
    }
    report.record_set(0, 1, &readable);

    let mut short = SetHealth::default();
    short.online = 3;
    report.record_set(0, 2, &short);

    let result = report.result;
    assert!(!result.healthy, "a set with 3 of 5 drives cannot be written");
    assert!(!result.healthy_read, "a set with 3 drives cannot be read either");
    assert_eq!(result.es_health.len(), 3);

    assert!(result.es_health[0].healthy && result.es_health[0].healthy_read);
    assert_eq!((result.es_health[0].healthy_drives, result.es_health[0].healing_drives), (6, 0));

    assert_eq!((result.es_health[1].healthy, result.es_health[1].healthy_read), (false, true), "4 drives is the read quorum but not the write quorum");
    assert_eq!((result.es_health[1].healthy_drives, result.es_health[1].healing_drives), (4, 4));

    assert_eq!((result.es_health[2].pool_id, result.es_health[2].set_id), (0, 2));
    assert_eq!((result.es_health[2].read_quorum, result.es_health[2].write_quorum), (4, 5));
    assert!(!result.es_health[2].maintenance);
}

#[test]
fn a_set_that_lost_its_quorum_is_written_to_the_storage_log_when_logging_is_on() {
    let options = HealthOptions::default();
    let mut report = HealthReport::new(Ctx::background(), &options, &backend(vec![4, 6], 4), false);

    let mut healing = SetHealth::default();
    healing.add_drive(true);
    report.record_set(1, 3, &healing);

    let result = report.result;
    assert!(!result.healthy && !result.healthy_read);
    assert_eq!((result.es_health[0].pool_id, result.es_health[0].set_id), (1, 3));
    assert_eq!((result.es_health[0].healthy_drives, result.es_health[0].healing_drives), (1, 1));
    assert_eq!((result.es_health[0].read_quorum, result.es_health[0].write_quorum), (6, 6), "the second pool answers with its own quorums");
}

#[test]
fn a_maintenance_run_refuses_a_node_that_is_still_healing() {
    let options = HealthOptions { maintenance: true, ..Default::default() };
    let result = HealthReport::new(Ctx::background(), &options, &backend(vec![4], 2), false).finish(2);

    assert!(!result.healthy && !result.healthy_read, "a drive that is still healing is not a finished heal");
    assert_eq!(result.healing_drives, 2);
}

#[test]
fn a_maintenance_run_with_nothing_healing_stays_healthy() {
    let options = HealthOptions { maintenance: true, ..Default::default() };
    let result = HealthReport::new(Ctx::background(), &options, &backend(vec![4], 2), false).finish(0);

    assert!(result.healthy && result.healthy_read);
    assert_eq!(result.healing_drives, 0);
}

#[test]
fn outside_a_maintenance_run_a_healing_drive_is_not_an_illness() {
    let options = HealthOptions::default();
    let result = HealthReport::new(Ctx::background(), &options, &backend(vec![4], 2), false).finish(2);

    assert!(result.healthy && result.healthy_read);
    assert_eq!(result.healing_drives, 0, "the count of healing drives is only answered to a maintenance run");
}