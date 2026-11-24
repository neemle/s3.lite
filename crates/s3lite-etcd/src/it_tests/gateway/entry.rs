
#[derive(Clone, Debug)]
pub struct Entry {
    pub value: Vec<u8>,
    pub lease: i64,
    pub mod_revision: i64,
}
