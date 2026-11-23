use crate::domain::kernel::net::Port;

impl From<Port> for u16 {
    fn from(port: Port) -> Self {
        port.0
    }
}
