//! MQTT: the event-loop connection of the target driver and the thread that runs it, over `rumqttc`.

use std::time::Duration;

/// The notification stream of a client connection, as the driver of the target consumes it.
pub trait DriverConnection {
    fn next_event(&mut self) -> Option<Result<rumqttc::Event, rumqttc::ConnectionError>>;
    fn discard_pending_requests(&mut self);
}

impl DriverConnection for rumqttc::Connection {
    fn next_event(&mut self) -> Option<Result<rumqttc::Event, rumqttc::ConnectionError>> {
        self.recv().ok()
    }

    fn discard_pending_requests(&mut self) {
        self.eventloop.clean();
        self.eventloop.pending.clear();
        self.eventloop.state.events.clear();
    }
}

/// The pause between two connection attempts of the driver after a failed session.
pub fn pause_before_reconnect() {
    std::thread::sleep(Duration::from_secs(1));
}

/// Runs `drive` over the connection on a thread of its own (paho runs its driver internally).
pub fn spawn_driver_thread(mut connection: rumqttc::Connection, drive: impl FnOnce(&mut rumqttc::Connection) + Send + 'static) {
    std::thread::spawn(move || drive(&mut connection));
}
