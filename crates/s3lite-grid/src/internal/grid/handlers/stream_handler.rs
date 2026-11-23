use crate::internal::grid::handlers::StreamHandlerFn;

// StreamHandler handles server to caller streams, with flow control: the caller releases the output capacity
// as it takes the responses.
#[derive(Clone)]
pub struct StreamHandler {
    // Handle an incoming request. Initial payload is sent.
    // Response packets can be sent at any time.
    // Any non-nil error sent as response means no more responses are sent.
    pub handle: StreamHandlerFn,

    // Subroute for handler.
    // Subroute must be static and clients should specify a matching subroute.
    // Should not be set unless there are different handlers for the same HandlerID.
    pub subroute: String,

    // OutCapacity is the output capacity. If <= 0 capacity will be 1.
    pub out_capacity: i32,
}
