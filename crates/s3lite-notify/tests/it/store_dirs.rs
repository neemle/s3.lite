//! Where the queue of an MQTT target lives: in its own directory once it has one, else in the one an earlier build wrote
//! for the same target.
use crate::common::{clean, dead_addr, ev, TempDir};
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_notify::internal::event::target::{self, MQTTArgs, MQTTTarget};
use std::sync::Arc;

fn queued(queue_dir: &TempDir) -> Arc<MQTTTarget> {
    let broker = xnet::parse_url(&format!("tcp://{}", dead_addr())).unwrap();
    let args = MQTTArgs { enable: true, broker, topic: "events".to_string(), qo_s: 1, queue_dir: queue_dir.path(), ..Default::default() };
    target::new_mqtt_target("moved", args, Arc::new(|_ctx, _err, _id, _kind| {})).unwrap()
}

fn directories(queue_dir: &TempDir) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(&queue_dir.0).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

fn events_in(queue_dir: &TempDir, name: &str) -> usize {
    std::fs::read_dir(queue_dir.0.join(name)).unwrap().count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_directory_of_an_earlier_build_is_taken_over_until_the_target_has_its_own() {
    let _e = clean();
    let queue = TempDir::new("earlier");
    // a file and a directory with an unusable name are not queues of an earlier build
    std::fs::write(queue.0.join("acme-mqtt-moved"), "").unwrap();
    std::fs::create_dir(queue.0.join("-mqtt-moved")).unwrap();
    std::fs::create_dir(queue.0.join("older-mqtt-moved")).unwrap();

    let target = queued(&queue);
    target.save(ev("photos", "cat.png")).unwrap();
    assert_eq!(events_in(&queue, "older-mqtt-moved"), 1, "{:?}", directories(&queue));
    drop(target);

    std::fs::create_dir(queue.0.join("s3lite-mqtt-moved")).unwrap();
    queued(&queue).save(ev("photos", "dog.png")).unwrap();
    assert_eq!(events_in(&queue, "s3lite-mqtt-moved"), 1, "{:?}", directories(&queue));
    assert_eq!(events_in(&queue, "older-mqtt-moved"), 1);
}
