use crate::ldap_server::fake::Ctl;
use crate::ldap_server::fake::Op;

#[derive(Clone, Debug)]
pub struct Req {
    pub id: i64,
    pub op: Op,
    pub controls: Vec<Ctl>,
}
