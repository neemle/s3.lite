use crate::ldap_server::fake::Req;
use crate::ldap_server::fake::Out;

// ------------------------------------------------------------------------------------------------
// the server
// ------------------------------------------------------------------------------------------------

pub(crate) type Handler = Box<dyn FnMut(&Req) -> Vec<Out> + Send>;
