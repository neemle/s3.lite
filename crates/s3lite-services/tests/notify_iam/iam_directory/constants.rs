
pub(super) const GROUP_FILTER: &str = "(&(objectClass=groupOfNames)(member=%d))";

pub(super) const CAROL: &str = "uid=carol,ou=people,dc=example,dc=org";

pub(super) const DAVE: &str = "uid=dave,ou=people,dc=example,dc=org";

pub(super) const ERIN: &str = "uid=erin,ou=people,dc=example,dc=org";

pub(super) const ADMINS: &str = "cn=admins,ou=groups,dc=example,dc=org";

pub(super) const DEVS: &str = "cn=devs,ou=groups,dc=example,dc=org";

pub(super) const STALE_GROUP: &str = "cn=stale,ou=groups,dc=example,dc=org";
