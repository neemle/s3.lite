//! What the info of the server and the health report are made of: the status of the LDAP provider and of the KMS, the
//! certificates of a TLS server, the Kubernetes version, the pools with a healing drive, and the anonymization of the hosts.

mod constants;
mod health_are;
mod its_storage;
mod sink;
mod notifier;
mod down_kms;

