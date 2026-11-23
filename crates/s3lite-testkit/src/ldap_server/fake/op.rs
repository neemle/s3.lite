use crate::ldap_server::fake::Filter;

#[derive(Clone, Debug)]
pub enum Op {
    Bind { dn: String, pw: String },
    Search { base: String, scope: i64, filter: Filter, attrs: Vec<String> },
    Extended { oid: String },
    Unbind,
    Other(u8),
}
