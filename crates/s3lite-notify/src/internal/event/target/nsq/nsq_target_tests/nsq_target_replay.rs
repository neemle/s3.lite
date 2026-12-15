use super::*;

#[derive(Default)]
struct MemoryQueue(Mutex<Option<event::Event>>);

impl store::Store<event::Event> for MemoryQueue {
    fn put(&self, event: event::Event) -> Result<store::Key> {
        *self.0.lock().unwrap() = Some(event);
        Ok(queued_key())
    }

    fn put_multiple(&self, _events: Vec<event::Event>) -> Result<store::Key> {
        unreachable!("NSQ saves one event at a time")
    }

    fn get_value(&self, key: &store::Key) -> Result<event::Event> {
        assert_eq!(key, &queued_key());
        self.0
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound).into())
    }

    fn get_multiple(&self, key: &store::Key) -> Result<Vec<event::Event>> {
        self.get_value(key).map(|entry| vec![entry])
    }

    fn get_raw(&self, key: &store::Key) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&self.get_value(key)?)?)
    }

    fn length(&self) -> i32 {
        i32::from(self.0.lock().unwrap().is_some())
    }

    fn list_all(&self) -> Vec<store::Key> {
        if self.length() == 0 {
            Vec::new()
        } else {
            vec![queued_key()]
        }
    }

    fn delete_key(&self, key: &store::Key) -> Result<()> {
        assert_eq!(key, &queued_key());
        self.0.lock().unwrap().take();
        Ok(())
    }

    fn open(&self) -> Result<()> {
        Ok(())
    }
}

fn queued_key() -> store::Key {
    store::Key {
        name: "notification".into(),
        item_count: 1,
        ..Default::default()
    }
}

#[test]
fn nsq_replay_keeps_failed_delivery_and_acknowledges_success_once() {
    use store::Store;

    let broker = Arc::new(MemoryProducer::default());
    let queue = Arc::new(MemoryQueue::default());
    let target = Arc::new(target_with(broker.clone(), Some(queue.clone()), Arc::new(|_, _, _, _| {})));
    let list = event::new_target_list(&s3lite_ctx::Ctx::background());
    list.add_entry(vec![target.clone()]).unwrap();

    target.save(created_event()).unwrap();
    assert_eq!(queue.length(), 1);
    assert_eq!(list.stats().target_stats[&target.id()].current_queue, 1);
    assert!(broker.deliveries.lock().unwrap().is_empty());

    broker.fail_publish.store(true, Ordering::SeqCst);
    let replay: &dyn store::Target = target.as_ref();
    assert_eq!(replay.name(), target.id().string());
    let error = replay.send_from_store(queued_key()).unwrap_err();
    assert!(error.to_string().contains("publish interrupted"));
    assert_eq!(queue.length(), 1);

    broker.fail_publish.store(false, Ordering::SeqCst);
    target.send_from_store(queued_key()).unwrap();
    target.send_from_store(queued_key()).unwrap();

    assert!(queue.list_all().is_empty());
    assert_eq!(list.stats().target_stats[&target.id()].current_queue, 0);
    let deliveries = broker.deliveries.lock().unwrap();
    assert_eq!(deliveries.len(), 1);
    assert_eq!(deliveries[0].1["Key"], "archive/daily report.csv");
}

#[test]
fn refused_nsq_bootstrap_returns_the_refusal_without_a_log() {
    let broker = Arc::new(MemoryProducer {
        ping_error: Some(io::ErrorKind::ConnectionRefused),
        ..Default::default()
    });
    let logs = Arc::new(AtomicUsize::new(0));
    let count = logs.clone();
    let target = target_with(
        broker.clone(),
        None,
        Arc::new(move |_, error, _, _| {
            if error.is_some() {
                count.fetch_add(1, Ordering::SeqCst);
            }
        }),
    );

    let error = target.save(created_event()).unwrap_err();

    assert!(crate::pkg::net::is_conn_refused_err(&error), "the refusal itself reaches the caller: {error}");
    assert_eq!(logs.load(Ordering::SeqCst), 0);
    assert_eq!(broker.stops.load(Ordering::SeqCst), 1);
}

#[test]
fn a_closed_nsq_target_refuses_to_make_its_producer() {
    let broker = Arc::new(MemoryProducer::default());
    let target = target_with(broker.clone(), None, Arc::new(|_, _, _, _| {}));
    target.close().unwrap();

    let error = target.init_nsq().unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert_eq!(broker.stops.load(Ordering::SeqCst), 0);
    assert_eq!(broker.deliveries.lock().unwrap().len(), 0);
}

#[test]
fn an_nsq_target_refuses_an_event_whose_object_key_is_not_escaped() {
    let broker = Arc::new(MemoryProducer::default());
    let target = target_with(broker.clone(), None, Arc::new(|_, _, _, _| {}));
    target.save(created_event()).unwrap();
    let mut broken = created_event();
    broken.s3.object.key = "daily%escape.csv".into();

    let error = target.send(broken).unwrap_err();

    assert_eq!(error.to_string(), r#"invalid URL escape "%es""#);
    assert_eq!(broker.deliveries.lock().unwrap().len(), 1, "nothing is published for a broken key");
    target.close().unwrap();
}
