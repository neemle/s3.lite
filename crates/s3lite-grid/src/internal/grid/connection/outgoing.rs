
// What the write loop has to do next.
pub(super) enum Outgoing {
    Send(Vec<u8>),
    Skip,
    Stop,
}
