
#[derive(Default)]
pub(super) struct Behaviour {
    /// Answer every publish with a negative acknowledgement.
    pub(super) nack: bool,
    /// Refuse exchange declarations by closing the channel.
    pub(super) refuse_exchange: bool,
    /// Refuse the switch to publisher confirms by closing the channel.
    pub(super) refuse_confirms: bool,
    /// Refuse to open a channel by closing the connection.
    pub(super) refuse_channels: bool,
}
