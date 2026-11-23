use crate::prelude::Result;

pub trait EndpointsListExt {
    fn add(&mut self, arg: &str) -> Result<()>;
}
