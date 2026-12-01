use super::super::new_amqp_target;
use super::{AMQPArgs, AMQPTarget, AmqpSession, AmqpSessionChannel, store};
use std::cell::RefCell;
use std::io;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
enum BrokerMode {
    Ready,
    Closed,
    ChannelLimit,
    RefusesConfirms,
}

type Operations = Rc<RefCell<Vec<(&'static str, &'static str)>>>;

#[derive(Clone, Debug)]
struct Broker {
    label: &'static str,
    mode: BrokerMode,
    operations: Operations,
}

impl Broker {
    fn record(&self, operation: &'static str) {
        self.operations.borrow_mut().push((self.label, operation));
    }
}

impl AmqpSession for Broker {
    type Channel = Self;

    fn open_event_channel(&self) -> anyhow::Result<Self::Channel> {
        self.record("open channel");
        match self.mode {
            BrokerMode::Closed => {
                Err(lapin::Error::from(lapin::ErrorKind::InvalidConnectionState(lapin::ConnectionState::Closed)).into())
            }
            BrokerMode::ChannelLimit => Err(lapin::Error::from(lapin::ErrorKind::ChannelsLimitReached).into()),
            _ => Ok(self.clone()),
        }
    }

    fn close_connection(&self) -> anyhow::Result<()> {
        self.record("close connection");
        Ok(())
    }
}

impl AmqpSessionChannel for Broker {
    fn enable_event_confirms(&self) -> anyhow::Result<()> {
        self.record("enable confirms");
        anyhow::ensure!(
            !matches!(self.mode, BrokerMode::RefusesConfirms),
            "confirm.select rejected"
        );
        Ok(())
    }

    fn close_event_channel(&self) -> anyhow::Result<()> {
        self.record("close channel");
        Ok(())
    }
}

fn target(confirms: bool) -> Arc<AMQPTarget> {
    let args = AMQPArgs {
        enable: true,
        url: "amqp://queue.example:5672/archive".into(),
        publisher_confirms: confirms,
        ..Default::default()
    };
    new_amqp_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap()
}

#[test]
fn amqp_reconnects_only_after_the_cached_connection_closes() {
    let operations = Operations::default();
    let mut cached = Some(Broker {
        label: "cached",
        mode: BrokerMode::Closed,
        operations: operations.clone(),
    });
    let replacement = Broker {
        label: "replacement",
        mode: BrokerMode::Ready,
        operations: operations.clone(),
    };
    let target = target(true);

    let (channel, confirms) = target
        .channel_with(&mut cached, &|| {
            replacement.record("dial");
            Ok(replacement.clone())
        })
        .unwrap();
    assert_eq!(channel.label, "replacement");
    assert_eq!(cached.as_ref().unwrap().label, "replacement");
    assert!(confirms);
    target
        .channel_with(&mut cached, &|| panic!("the cached connection is now healthy"))
        .unwrap();

    assert_eq!(
        *operations.borrow(),
        [
            ("cached", "open channel"),
            ("cached", "close connection"),
            ("replacement", "dial"),
            ("replacement", "open channel"),
            ("replacement", "enable confirms"),
            ("replacement", "open channel"),
            ("replacement", "enable confirms"),
        ]
    );
}

#[test]
fn amqp_reports_channel_limits_on_the_same_connection() {
    let operations = Operations::default();
    let limit = Broker {
        label: "full",
        mode: BrokerMode::ChannelLimit,
        operations: operations.clone(),
    };
    let mut cached = Some(limit.clone());
    let target = target(false);

    let error = target
        .channel_with(&mut cached, &|| panic!("channel pressure is not disconnection"))
        .unwrap_err();
    assert!(matches!(
        error.downcast_ref::<lapin::Error>().unwrap().kind(),
        lapin::ErrorKind::ChannelsLimitReached
    ));
    assert_eq!(cached.as_ref().unwrap().label, "full");
    let mut new_slot = None;
    let error = target.channel_with(&mut new_slot, &|| Ok(limit.clone())).unwrap_err();
    assert!(matches!(
        error.downcast_ref::<lapin::Error>().unwrap().kind(),
        lapin::ErrorKind::ChannelsLimitReached
    ));
    assert!(new_slot.is_none());
    assert_eq!(
        *operations.borrow(),
        [("full", "open channel"), ("full", "open channel")]
    );
}

#[test]
fn amqp_closes_a_channel_when_enabling_confirms_fails() {
    let operations = Operations::default();
    let dialed = Broker {
        label: "new",
        mode: BrokerMode::RefusesConfirms,
        operations: operations.clone(),
    };
    let mut cached = None;

    let error = target(true)
        .channel_with(&mut cached, &|| Ok(dialed.clone()))
        .unwrap_err();
    assert_eq!(error.to_string(), "confirm.select rejected");
    let (channel, confirms) = target(false)
        .channel_with(&mut cached, &|| panic!("the connection remains usable"))
        .unwrap();

    assert_eq!(channel.label, "new");
    assert!(!confirms);
    assert_eq!(
        *operations.borrow(),
        [
            ("new", "open channel"),
            ("new", "enable confirms"),
            ("new", "close channel"),
            ("new", "open channel"),
        ]
    );
}

#[test]
fn amqp_maps_a_refused_new_broker_to_not_connected() {
    let mut cached: Option<Broker> = None;
    let error = target(false)
        .channel_with(&mut cached, &|| {
            Err(io::Error::from(io::ErrorKind::ConnectionRefused).into())
        })
        .unwrap_err();

    assert_eq!(
        error.downcast_ref::<store::StoreError>(),
        Some(&store::StoreError::NotConnected)
    );
    assert!(cached.is_none());
}
