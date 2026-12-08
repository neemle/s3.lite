
/// ErrorConfig holds the config error types (the reference type-set constraint `ErrConfigGeneric |
/// ErrConfigNotFound`)
pub trait ErrorConfig: Default {
    fn set_msg(&mut self, message: String);
}
