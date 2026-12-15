//! The runtime ports (clock, randomness, configuration snapshots) and the node facts of a fixed node.
use s3lite_ports::hubs::node::{ClusterTopology, DeploymentMode, FixedNodeFacts, NodeIdentity};
use s3lite_ports::hubs::runtime::{Clock, ConfigPublisher, ConfigView, ManualClock, Rng, SeededRng, SettingCell, SystemClock};
use s3lite_time::Timestamp;
use std::time::{Duration, Instant};

#[test]
fn a_fixed_node_answers_what_it_was_given() {
    let facts = FixedNodeFacts {
        local_node_name: "node-1:9000".to_string(),
        deployment_id: "deployment".to_string(),
        is_dist_erasure: true,
        is_erasure: true,
        domain_names: vec!["s3.example.test".to_string()],
        ..Default::default()
    };
    assert_eq!(facts.local_node_name(), "node-1:9000");
    assert_eq!(facts.deployment_id(), "deployment");
    assert!(facts.is_dist_erasure() && facts.is_erasure());
    assert_eq!(facts.domain_names(), ["s3.example.test"]);
    assert!(facts.endpoints().is_empty());
}

#[test]
fn a_manual_clock_moves_only_when_it_is_told_to() {
    let start = Timestamp::from_secs_nanos(1_000, 0);
    let clock = ManualClock::at(start);
    let first = clock.monotonic();
    assert_eq!(clock.now(), start);
    assert_eq!(clock.monotonic(), first);
    clock.advance(Duration::from_secs(90));
    assert_eq!(clock.now(), Timestamp::from_secs_nanos(1_090, 0));
    assert_eq!(clock.monotonic() - first, Duration::from_secs(90));
}

#[test]
fn the_system_clock_is_the_clock_of_the_system() {
    let (before, earlier) = (Timestamp::now(), Instant::now());
    let (now, monotonic) = (SystemClock.now(), SystemClock.monotonic());
    assert!(before.0 <= now.0 && now.0 <= Timestamp::now().0);
    assert!(earlier <= monotonic && monotonic <= Instant::now());
}

#[test]
fn a_seeded_source_gives_the_same_numbers_again() {
    let (first, second) = (SeededRng::new(7), SeededRng::new(7));
    let numbers: Vec<u64> = (0..4).map(|_| first.next_u64()).collect();
    assert_eq!(numbers, (0..4).map(|_| second.next_u64()).collect::<Vec<_>>());
    assert!(numbers.windows(2).all(|pair| pair[0] != pair[1]));

    let fraction = SeededRng::new(9).next_f64();
    assert!((0.0..1.0).contains(&fraction));
    assert_eq!(fraction, (SeededRng::new(9).next_u64() >> 11) as f64 / (1u64 << 53) as f64);

    let mut bytes = [0u8; 11];
    SeededRng::new(9).fill_bytes(&mut bytes);
    let words = SeededRng::new(9);
    let expected: Vec<u8> = (0..2).flat_map(|_| words.next_u64().to_le_bytes()).take(11).collect();
    assert_eq!(bytes.to_vec(), expected, "whole words, then the start of one");
}

#[tokio::test]
async fn a_view_follows_its_publisher_until_the_publisher_is_gone() {
    let publisher: ConfigPublisher<u32> = ConfigPublisher::default();
    let mut view = publisher.view();
    assert_eq!(*view.snapshot(), 0);
    publisher.publish(5);
    assert!(view.changed().await);
    assert_eq!(*publisher.view_ref().snapshot(), 5);
    drop(publisher);
    assert!(!view.changed().await);
    assert_eq!(*ConfigView::fixed("kept").snapshot(), "kept");
}

#[test]
fn every_change_of_a_setting_reaches_the_views_taken_before_it() {
    static SETTING: SettingCell<Vec<u8>> = SettingCell::new(|| vec![1]);
    let view = SETTING.view();
    assert_eq!(*SETTING.read(), [1]);
    SETTING.set(vec![2]);
    assert_eq!(*view.snapshot(), [2]);
    {
        let mut editing = SETTING.write();
        editing.push(3);
        assert_eq!(*editing, [2, 3]);
        assert_eq!(*view.snapshot(), [2], "published when the edit ends");
    }
    assert_eq!(*SETTING.view_ref().snapshot(), [2, 3]);
    assert_eq!(SETTING.update(|value| value.pop()), Some(3));
    assert_eq!(format!("{SETTING:?}"), "SettingCell([2])");
    assert!(SettingCell::<u8>::default().read().eq(&0));
}
