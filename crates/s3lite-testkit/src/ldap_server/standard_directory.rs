//! The directory most tests search: one suffix, people, groups, a service account.
use super::fake::{Dir, Entry};

pub const BASE: &str = "dc=example,dc=org";
pub const PEOPLE: &str = "ou=people,dc=example,dc=org";
pub const PEOPLE2: &str = "ou=people2,dc=example,dc=org";
pub const GROUPS: &str = "ou=groups,dc=example,dc=org";
pub const SVC_DN: &str = "cn=readonly,ou=svc,dc=example,dc=org";
pub const SVC_PW: &str = "svcpass";
pub const ALICE: &str = "uid=alice,ou=people,dc=example,dc=org";
pub const BOB: &str = "uid=bob,ou=people,dc=example,dc=org";

fn person(uid: &str, cn: &str, ou: &str) -> Entry {
    let mail = format!("{}@example.org", uid);
    let dn = format!("uid={},{}", uid, ou);
    Entry::new(&dn, &[("objectClass", &["inetOrgPerson"]), ("uid", &[uid]), ("cn", &[cn]), ("mail", &[mail.as_str()]), ("sn", &["Surname"])])
}

fn group(cn: &str, members: &[&str], uids: &[&str]) -> Entry {
    let dn = format!("cn={},{}", cn, GROUPS);
    Entry::new(&dn, &[("objectClass", &["groupOfNames"]), ("cn", &[cn]), ("member", members), ("memberUid", uids)])
}

fn ou(name: &str) -> Entry {
    Entry::new(&format!("ou={},{}", name, BASE), &[("objectClass", &["organizationalUnit"]), ("ou", &[name])])
}

/// suffix, three organizational units (plus people2 and svc), five people, three groups, the service account.
pub fn standard() -> Dir {
    let mut directory = Dir::default()
        .user(SVC_DN, SVC_PW)
        .user(ALICE, "alicepw")
        .with(Entry::new(BASE, &[("objectClass", &["top", "domain"]), ("dc", &["example"])]))
        .with(ou("people"))
        .with(ou("people2"))
        .with(ou("groups"))
        .with(ou("svc"))
        .with(Entry::new(SVC_DN, &[("objectClass", &["applicationProcess"]), ("cn", &["readonly"])]));
    for (uid, cn) in [("alice", "Alice A"), ("bob", "Bob B"), ("carol", "Carol C"), ("dave", "Dave D"), ("erin", "Erin E")] {
        directory = directory.with(person(uid, cn, PEOPLE));
    }
    directory = directory.with(person("alice", "Alice Again", PEOPLE2));
    directory.with(group("admins", &[ALICE], &["alice"])).with(group("devs", &[ALICE, BOB], &["alice", "bob"])).with(group("Ops Team", &[BOB], &["bob"]))
}
