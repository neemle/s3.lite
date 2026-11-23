use crate::cmd::{
    AppState, AuthCtx, HostPorts, TeleState,
};

/// What a bootstrap trace event needs: the node name and the places the event goes to. Built from the process state
/// (`app`) or from the handles of an object layer (`&ObjectLayerDeps`).
#[derive(Clone, Copy)]
pub struct BootTrace<'a> {
    pub tele: &'a TeleState,
    pub rt: HostPorts<'a>,
}

impl<'a> From<&'a AppState> for BootTrace<'a> {
    fn from(app: &'a AppState) -> Self {
        Self { tele: &app.tele, rt: app.host_ports() }
    }
}

impl<'a> From<&AuthCtx<'a>> for BootTrace<'a> {
    fn from(auth: &AuthCtx<'a>) -> Self {
        Self { tele: auth.tele, rt: auth.host }
    }
}
