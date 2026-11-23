use crate::prelude::Error;

pub(crate) struct Ioret<V> {
    pub val: Option<V>,
    pub err: Option<Error>,
}
