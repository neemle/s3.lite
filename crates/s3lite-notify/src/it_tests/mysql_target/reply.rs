
/// What the fake server does after one command packet.
pub(super) enum Reply {
    Quit,
    Skip,
    Send(Vec<u8>),
}
