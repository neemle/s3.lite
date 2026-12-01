use crate::pkg::go_ldap as goldap;
use anyhow::anyhow;
use crate::prelude::Result;
use std::time::Duration;
use crate::pkg::ldap::dn_search::{dial_start_tls, get_groups, host_and_address, no_attrs_spec, search_user_base, whole_subtree_search};
use crate::pkg::ldap::DNSearchResult;
use crate::pkg::ldap::BaseDNInfo;
use crate::pkg::ldap::TlsConfig;
use super::dns_srv::{self, DnsConf, SRV};

#[cfg(test)]
#[path = "offline_config_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "connector_tests.rs"]
pub(super) mod connector_tests;

/// Config contains configuration to connect to an LDAP server.
#[derive(Clone, Debug, Default)]
pub struct Config {
    pub enabled: bool,

    // E.g. "ldap.s3.lite.io:636"
    pub server_addr: String,
    pub srv_record_name: String,
    pub server_insecure: bool, // allows plain text connection to LDAP server
    pub server_start_tls: bool, // allows using StartTLS connection to LDAP server
    pub tls: Option<TlsConfig>, // TLS client config
    pub resolver: Option<super::dns_srv::DnsConf>, // resolver of the SRV lookup (None: the system one, /etc/resolv.conf)

    // Lookup bind LDAP service account
    pub lookup_bind_dn: String,
    pub lookup_bind_password: String,

    // User DN search parameters
    pub user_dn_search_base_dist_name: String,
    // this is a computed value from UserDNSearchBaseDistName
    pub user_dn_search_base_dist_names: Vec<BaseDNInfo>,
    pub user_dn_search_filter: String,

    // Additional attributes to fetch from the user DN search.
    pub user_dn_attributes: String,
    // this is a computed value from UserDNAttributes
    pub user_dn_attributes_list: Vec<String>,

    // Group search parameters
    pub group_search_base_dist_name: String,
    // this is a computed value from GroupSearchBaseDistName
    pub group_search_base_dist_names: Vec<BaseDNInfo>,
    pub group_search_filter: String,
}

pub(super) trait DirectoryIo {
    fn lookup_srv(&self, resolver: Option<&DnsConf>, service: &str, transport: &str, name: &str) -> Result<(String, Vec<SRV>)>;
    fn dial_url(&self, url: &str, options: Vec<goldap::DialOpt>) -> Result<goldap::Conn>;
}

pub(super) struct SystemDirectoryIo;

impl DirectoryIo for SystemDirectoryIo {
    fn lookup_srv(&self, resolver: Option<&DnsConf>, service: &str, transport: &str, name: &str) -> Result<(String, Vec<SRV>)> {
        resolver.map_or_else(|| dns_srv::lookup_srv(service, transport, name), |conf| dns_srv::lookup_srv_with(conf, service, transport, name))
    }

    fn dial_url(&self, url: &str, options: Vec<goldap::DialOpt>) -> Result<goldap::Conn> {
        goldap::dial_url(url, options)
    }
}

impl Config {
/// Clone creates a copy of the config.
    pub fn duplicate(&self) -> Config {
        self.clone()
    }

fn connect(&self, host: &str, ldap_addr: &str, io: &dyn DirectoryIo) -> Result<goldap::Conn> {
        let mut options: Vec<goldap::DialOpt> = vec![goldap::DialOpt::Timeout(Duration::from_secs(30))];
        // StartTLS wins over ServerInsecure when both are set. Both settings dial plain either way; the difference
        // is whether the connection is then upgraded.
        let mut ldap_conn = if self.server_insecure && !self.server_start_tls {
            io.dial_url(&format!("ldap://{}", ldap_addr), options)?
        } else {
            // We need to fix up the ServerName in the TLS config to match the host name to which we are actually
            // connecting - this may be different from the originally configured host name if this ldapAddr was
            // derived from an SRV lookup.
            // A Config that leaves TLS unset uses an empty tls.Config.
            let mut tls_config = self.tls.clone().unwrap_or_default();
            tls_config.server_name = host.to_string();
            if tls_config.insecure_skip_verify {
                options.push(goldap::DialOpt::InsecureSkipVerify(true));
            }
            if self.server_start_tls {
                dial_start_tls(ldap_addr, options, &tls_config, io)?
            } else {
                options.push(goldap::DialOpt::TLSConfig(tls_config.to_rustls()));
                io.dial_url(&format!("ldaps://{}", ldap_addr), options)?
            }
        };
        ldap_conn.set_timeout(Duration::from_secs(30)); // Change default timeout to 30 seconds.
        Ok(ldap_conn)
    }

/// Connect connect to ldap server.
    pub fn open_connection(&self) -> Result<goldap::Conn> {
        self.open_connection_with(&SystemDirectoryIo)
    }

    pub(super) fn open_connection_with(&self, io: &dyn DirectoryIo) -> Result<goldap::Conn> {
        if !self.enabled {
            return Err(anyhow!("ldap is not configured"));
        }

        let srv_name = match self.srv_record_name.as_str() {
            "on" | "ldap" | "ldaps" => self.server_addr.clone(),
            "" => String::new(),
            _ => return Err(anyhow!("invalid SRV Record Name parameter")),
        };

        if srv_name == "" {
            // No SRV Record lookup case.
            let (host, address) = host_and_address(&self.server_addr)?;
            return self.connect(&host, &address, io);
        }

        // SRV Record lookup is enabled.
        self.connect_srv(&srv_name, io)
    }

// connectSRV - looks the servers up with a DNS SRV query and returns a connection to the first one that answers
    fn connect_srv(&self, srv_name: &str, io: &dyn DirectoryIo) -> Result<goldap::Conn> {
        let (srv_service, srv_proto) = match self.srv_record_name.as_str() {
            "ldap" | "ldaps" => (self.srv_record_name.as_str(), "tcp"),
            _ => ("", ""),
        };
        let (_, addrs) = io.lookup_srv(self.resolver.as_ref(), srv_service, srv_proto, srv_name)
            .map_err(|err| anyhow!("DNS SRV Record lookup error: {}", err))?;

        let mut errs: Vec<anyhow::Error> = Vec::new();

        // Return a connection to the first server to which we could connect.
        for address in &addrs {
            // SRV targets are rooted ("ldap1.example.com."); dial and verify the TLS name without the root dot, as written
            // in certificates and in the hosts file.
            let host = address.target.trim_end_matches('.');
            match self.connect(host, &format!("{}:{}", host, address.port), io) {
                Ok(connection) => return Ok(connection),
                Err(err) => errs.push(err),
            }
        }

        // If none of the servers could connect, we all the errors.
        let err_msgs: Vec<String> =
            errs.iter().enumerate().map(|(i, error)| format!("Connect err to {}:{} - {}", addrs[i].target, addrs[i].port, error)).collect();
        Err(anyhow!("could not connect to any LDAP server: {}", err_msgs.join("; ")))
    }

/// LookupBind connects to LDAP server using the bind user credentials.
    pub fn lookup_bind(&self, connection: &mut goldap::Conn) -> Result<()> {
        let res = if self.lookup_bind_password == "" {
            connection.unauthenticated_bind(&self.lookup_bind_dn)
        } else {
            connection.bind(&self.lookup_bind_dn, &self.lookup_bind_password)
        };
        if let Err(error) = res {
            if goldap::is_error_with_code(&error, 49) {
                return Err(anyhow!("ldap lookup bind user invalid credentials error: {}", error));
            }
            return Err(anyhow!("ldap client: {}", error));
        }
        Ok(())
    }

/// GetUserDNSearchBaseDistNames returns the user DN search base DN list.
    pub fn get_user_dn_search_base_dist_names(&self) -> Vec<BaseDNInfo> {
        self.user_dn_search_base_dist_names.clone()
    }

/// GetUserDNAttributesList returns the user attributes list.
    pub fn get_user_dn_attributes_list(&self) -> Vec<String> {
        self.user_dn_attributes_list.clone()
    }

/// GetGroupSearchBaseDistNames returns the group search base DN list.
    pub fn get_group_search_base_dist_names(&self) -> Vec<BaseDNInfo> {
        self.group_search_base_dist_names.clone()
    }

/// LookupUsername searches for the DN of the user given their login username. conn is assumed to be using the
    /// lookup bind service account.
    ///
    /// It is required that the search return at most one result.
    ///
    /// If the user does not exist, an error is returned that starts with: "user DN not found for:"
    pub fn lookup_username(&self, connection: &mut goldap::Conn, username: &str) -> Result<DNSearchResult> {
        let attrs_to_fetch = if self.user_dn_attributes_list.len() > 0 { self.user_dn_attributes_list.clone() } else { no_attrs_spec() };

        let filter = self.user_dn_search_filter.replace("%s", &goldap::escape_filter(username));
        let mut found_dist_names: Vec<DNSearchResult> = Vec::new();
        for user_search_base in self.user_dn_search_base_dist_names.iter() {
            found_dist_names.extend(search_user_base(connection, user_search_base, &filter, &attrs_to_fetch)?);
        }
        if found_dist_names.len() == 0 {
            return Err(anyhow!("user DN not found for: {}", username));
        }
        if found_dist_names.len() != 1 {
            return Err(anyhow!("multiple DNs for {} found - please fix the search filter", username));
        }
        Ok(found_dist_names.remove(0))
    }

/// SearchForUserGroups finds the groups of the user.
    pub fn search_for_user_groups(&self, connection: &mut goldap::Conn, username: &str, bind_dn: &str) -> Result<Vec<String>> {
        // User groups lookup.
        let mut groups: Vec<String> = Vec::new();
        if self.group_search_filter != "" {
            let filter = expand_group_filter(&self.group_search_filter, username, bind_dn);
            for group_search_base in self.group_search_base_dist_names.iter() {
                let search_request = whole_subtree_search(&group_search_base.server_dn, &filter, no_attrs_spec());

                match get_groups(connection, &search_request) {
                    Ok(new_groups) => groups.extend(new_groups),
                    Err(error) => return Err(anyhow!("error finding groups of {}: {}", bind_dn, error)),
                }
            }
        }
        Ok(groups)
    }
}

fn expand_group_filter(template: &str, username: &str, bind_dn: &str) -> String {
    let username = goldap::escape_filter(username);
    let bind_dn = goldap::escape_filter(bind_dn);
    let mut filter = String::with_capacity(template.len());
    let mut remaining = template;
    while let Some((literal, placeholder)) = remaining.split_once('%') {
        filter.push_str(literal);
        let (replacement, rest) = match placeholder.as_bytes().first() {
            Some(b's') => (username.as_str(), &placeholder[1..]),
            Some(b'd') => (bind_dn.as_str(), &placeholder[1..]),
            _ => ("%", placeholder),
        };
        filter.push_str(replacement);
        remaining = rest;
    }
    filter.push_str(remaining);
    filter
}
