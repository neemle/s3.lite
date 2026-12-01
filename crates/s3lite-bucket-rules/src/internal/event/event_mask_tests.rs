use super::{Event, Name, OBJECT_CREATED_ALL, OBJECT_CREATED_PUT, OBJECT_SINGLE_TYPES_END};
use crate::internal::pubsub::Maskable;

#[test]
fn default_and_unrecognized_events_do_not_mask_any_subscription() {
    assert_eq!(Event::default().mask(), 0);
    assert_eq!(Maskable::mask(&Name::default()), 0);
    assert_eq!(OBJECT_SINGLE_TYPES_END.mask(), 0);
    assert_eq!(Name(-1).mask(), 0);
    assert_eq!(OBJECT_CREATED_PUT.mask(), 1 << 8);
    assert_eq!(OBJECT_CREATED_ALL.mask() & OBJECT_CREATED_PUT.mask(), OBJECT_CREATED_PUT.mask());
}
