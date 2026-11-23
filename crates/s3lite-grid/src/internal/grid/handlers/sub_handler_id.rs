use crate::internal::grid::msg::HandlerID;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct SubHandlerID(pub [u8; 32]);

impl Default for SubHandlerID {
    fn default() -> Self {
        SubHandlerID([0u8; 32])
    }
}

impl SubHandlerID {
pub(crate) fn with_handler(mut self, id: HandlerID) -> SubHandlerID {
        self.0[0] = id.0;
        self.0[1] = 0; // Reserved
        self
    }

// (Go: nil receiver returns "")
    pub fn string(&self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect::<String>()
    }
}
