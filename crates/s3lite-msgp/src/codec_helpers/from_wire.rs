use s3lite_time::Timestamp;
use crate::codec_helpers::Number;

// ---- wire conversions ----

/// Conversion of a decoded wire value into the Rust type of the field (`as` between numbers, `From` otherwise).
pub trait FromWire<Wire> {
    fn from_wire(wire: Wire) -> Self;
}

impl<Wire: Number, T: Number> FromWire<Wire> for T {
    fn from_wire(wire: Wire) -> Self {
        T::narrow(wire.widen())
    }
}

impl<T: From<String>> FromWire<String> for T {
    fn from_wire(wire: String) -> Self {
        T::from(wire)
    }
}

impl<T: From<bool>> FromWire<bool> for T {
    fn from_wire(wire: bool) -> Self {
        T::from(wire)
    }
}

impl<T: From<Vec<u8>>> FromWire<Vec<u8>> for T {
    fn from_wire(wire: Vec<u8>) -> Self {
        T::from(wire)
    }
}

impl<T: From<Timestamp>> FromWire<Timestamp> for T {
    fn from_wire(wire: Timestamp) -> Self {
        T::from(wire)
    }
}

/// A Go `time.Duration` travels as signed nanoseconds; a negative span reads as zero in a `std` duration.
impl FromWire<i64> for std::time::Duration {
    fn from_wire(wire: i64) -> Self {
        std::time::Duration::from_nanos(wire.max(0) as u64)
    }
}
