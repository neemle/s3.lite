
#[derive(Clone, Default, Debug)]
pub(crate) struct EnvKV {
    pub key: String,
    pub value: String,
    pub skip: bool,
}
