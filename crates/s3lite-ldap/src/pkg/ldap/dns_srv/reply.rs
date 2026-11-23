use crate::pkg::ldap::dns_srv::SRV;

pub(super) enum Reply {
    Answers(String, Vec<SRV>),
    NoSuchHost,
    Misbehaving,
}
