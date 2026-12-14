//! The latency of the last minute: sixty one-second slots that are cleared as time moves forward.
use s3lite_types::domain::types::last_minute::{AccElem, LastMinuteHistogram, LastMinuteLatency};
use crate::stored_constants::{SIZE_GREATER_THAN1_GI_B, SIZE_LAST_ELEM_MARKER, SIZE_LESS_THAN10_MI_B, SIZE_LESS_THAN1_KI_B};
use std::time::Duration;

fn element(total: i64, size: i64, n: i64) -> AccElem {
    AccElem { total, size, n }
}

fn now_seconds() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

#[test]
fn durations_accumulate_into_an_average() {
    let mut accumulated = AccElem::default();
    assert_eq!(accumulated.avg(), Duration::ZERO, "nothing is measured yet");
    accumulated.add(Duration::from_millis(10));
    accumulated.add(Duration::from_millis(30));
    assert_eq!((accumulated.n, accumulated.total), (2, 40_000_000));
    assert_eq!(accumulated.avg(), Duration::from_millis(20));
    accumulated.merge(element(60_000_000, 5, 1));
    assert_eq!((accumulated.n, accumulated.size), (3, 5));
}

#[test]
fn an_accumulated_element_is_a_timed_action() {
    let action = element(1_000, 20, 4).as_timed_action();
    assert_eq!((action.acc_time, action.bytes, action.count), (1_000, 20, 4));
}

#[test]
fn moving_forward_clears_the_seconds_in_between() {
    let mut latency = LastMinuteLatency::default();
    latency.add_all(100, element(1, 1, 1));
    latency.add_all(101, element(2, 2, 2));
    latency.add_all(102, element(3, 3, 3));

    latency.forward_to(100);
    assert_eq!(latency.last_sec, 102, "time never goes back");
    latency.forward_to(104);
    assert_eq!(latency.last_sec, 104);
    assert_eq!((latency.totals[100 % 60].n, latency.totals[101 % 60].n), (1, 2), "the older seconds are kept");
    assert_eq!(latency.totals[103 % 60].n, 0, "the seconds that passed are empty");

    latency.forward_to(104 + 60);
    assert!(latency.totals.iter().all(|slot| slot.n == 0), "a whole minute later nothing is left");
}

#[test]
fn the_latency_of_two_nodes_is_added_second_by_second() {
    let mut first = LastMinuteLatency::default();
    first.add_all(200, element(10, 1, 1));
    let mut second = LastMinuteLatency::default();
    second.add_all(205, element(20, 2, 2));

    let merged = first.merge(second);
    assert_eq!(merged.last_sec, 205);
    assert_eq!(merged.totals[200 % 60].n, 1);
    assert_eq!(merged.totals[205 % 60].total, 20);

    let reversed = second.merge(first);
    assert_eq!((reversed.last_sec, reversed.totals[200 % 60].total, reversed.totals[205 % 60].size), (205, 10, 2));
}

#[test]
fn the_total_of_the_last_minute_covers_what_was_added_now() {
    let mut latency = LastMinuteLatency::default();
    latency.add(Duration::from_millis(5));
    latency.add(Duration::from_millis(15));
    let total = latency.get_total();
    assert_eq!((total.n, total.total), (2, 20_000_000));
    assert!(latency.last_sec <= now_seconds());

    let mut stale = LastMinuteLatency::default();
    stale.add_all(now_seconds() - 3600, element(1, 1, 1));
    assert_eq!(stale.get_total().n, 0, "a second from an hour ago does not count");
}

#[test]
fn the_latency_of_a_minute_is_exchanged_as_sixty_elements() {
    let mut latency = LastMinuteLatency::default();
    latency.add_all(300, element(7, 8, 9));
    let json = serde_json::to_string(&latency).unwrap();
    let back: LastMinuteLatency = serde_json::from_str(&json).unwrap();
    assert_eq!((back.last_sec, back.totals[300 % 60].total), (300, 7));

    let short = r#"{"Totals":[{"Total":1,"Size":1,"N":1}],"LastSec":1}"#;
    let error = serde_json::from_str::<LastMinuteLatency>(short).unwrap_err();
    assert!(error.to_string().contains("expected 60 elements"), "{error}");
}
