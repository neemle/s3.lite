use crate::{
    AppState, BucketsState, HostPorts, IlmState, InfraState, LifeState, NotifyState, ReplState,
    TeleState,
};

/// The slices of the process state the notification system reads and acts on (named here instead of the whole state).
#[derive(Clone, Copy)]
pub struct NotificationDeps {
    pub runtime: HostPorts<'static>,
    pub infrastructure: &'static InfraState,
    pub bucket_systems: &'static BucketsState,
    pub replication: &'static ReplState,
    pub notifications: &'static NotifyState,
    pub telemetry: &'static TeleState,
    pub process_life: &'static LifeState,
    pub lifecycle_services: &'static IlmState,
    /// The whole state, for the one call that still needs it (the speed test of the local drives).
    pub process: &'static AppState,
}

impl NotificationDeps {
pub fn of(app: &'static AppState) -> Self {
        NotificationDeps { runtime: app.host_ports(), infrastructure: &app.infra, bucket_systems: &app.buckets, replication: &app.repl, notifications: &app.notify, telemetry: &app.tele, process_life: &app.life, lifecycle_services: &app.ilm, process: app }
    }
}
