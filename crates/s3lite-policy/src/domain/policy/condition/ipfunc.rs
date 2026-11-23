//! IpAddress / NotIpAddress (ipaddrfunc.go) with the parts of Go's net package they use.
use crate::domain::policy::condition::{key, value};
use crate::domain::policy::condition::func::Function;
use crate::domain::policy::condition::key::Key;
use crate::domain::policy::condition::keynames_gen::AWS_SOURCE_IP;
use crate::domain::policy::condition::name::{IP_ADDRESS, NOT_IP_ADDRESS, Name};
use crate::domain::policy::condition::value::{Value, ValueSet, get_values_by_key, new_value_set};
use std::collections::HashMap;
use base64::Engine as _;
use std::fmt::Write as _;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

/// Network - the (masked) address and the mask of a network: IPv4, also an IPv4-mapped IPv6 network, or IPv6.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Network {
    V4 { ip: u32, mask: u32 },
    V6 { ip: u128, mask: u128 },
}

/// IpNet - a net.IPNet; `parse_cidr` is the only way to make one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IpNet(Network);

/// parse_ip - net.ParseIP: Some(16 byte form) for an IPv4 dotted quad or an IPv6 address without zone.
pub fn parse_ip(text: &str) -> Option<Vec<u8>> {
    let octets = match IpAddr::from_str(text).ok()? {
        IpAddr::V4(address) => address.to_ipv6_mapped().octets(),
        IpAddr::V6(address) => address.octets(),
    };
    Some(octets.to_vec())
}

/// address_of - net.IP.To4 where it applies: the address of 4 or 16 bytes, an IPv4-mapped one as IPv4.
fn address_of(bytes: &[u8]) -> Option<IpAddr> {
    if let Ok(octets) = <[u8; 4]>::try_from(bytes) {
        return Some(IpAddr::from(octets));
    }
    let address = Ipv6Addr::from(<[u8; 16]>::try_from(bytes).ok()?);
    Some(address.to_ipv4_mapped().map_or(IpAddr::V6(address), IpAddr::V4))
}

/// dtoi - net.dtoi: the leading decimal digits of s, their count and whether there were any (and not too many).
fn dtoi(text: &str) -> (usize, usize, bool) {
    const BIG: usize = 0xFFFFFF;
    let mut n = 0usize;
    let mut i = 0usize;
    for byte in text.bytes() {
        if !byte.is_ascii_digit() {
            break;
        }
        n = n * 10 + (byte - b'0') as usize;
        if n >= BIG {
            return (BIG, i, false);
        }
        i += 1;
    }
    if i == 0 {
        return (0, 0, false);
    }
    (n, i, true)
}

/// parse_cidr - net.ParseCIDR; the error carries the Go message.
pub fn parse_cidr(text: &str) -> std::result::Result<IpNet, String> {
    let error = || format!("invalid CIDR address: {}", text);
    let (address, mask) = text.split_once('/').ok_or_else(error)?;
    let ip = IpAddr::from_str(address).map_err(|_| error())?;
    let bits = if ip.is_ipv4() { 32 } else { 128 };
    let (n, i, ok) = dtoi(mask);
    if !ok || i != mask.len() || n > bits {
        return Err(error());
    }
    // net.CIDRMask: the `n` leading bits set (a shift by the whole width leaves no bit)
    let prefix = n as u32;
    match ip {
        IpAddr::V4(address) => {
            let mask = u32::MAX.checked_shl(32 - prefix).unwrap_or(0);
            Ok(IpNet(Network::V4 { ip: u32::from(address) & mask, mask }))
        }
        IpAddr::V6(address) => {
            let mask = u128::MAX.checked_shl(128 - prefix).unwrap_or(0);
            let network = Ipv6Addr::from(u128::from(address) & mask);
            // an IPv4-mapped IPv6 network is an IPv4 network (net.IPNet.Contains and String use its 4 byte form)
            Ok(IpNet(match network.to_ipv4_mapped() {
                Some(ipv4) => Network::V4 { ip: u32::from(ipv4), mask: mask as u32 },
                None => Network::V6 { ip: u128::from(network), mask },
            }))
        }
    }
}

impl IpNet {
    /// String - net.IPNet.String(): "ip/ones" (the form used by the function's String and marshalling).
    pub fn string(&self) -> String {
        match &self.0 {
            Network::V4 { ip, mask } => format!("{}/{}", Ipv4Addr::from(*ip), mask.count_ones()),
            Network::V6 { ip, mask } => format!("{}/{}", Ipv6Addr::from(*ip), mask.count_ones()),
        }
    }

    /// Contains - net.IPNet.Contains: the bytes of an address (4 or 16) of the family of the network.
    pub fn includes(&self, ip: &[u8]) -> bool {
        match (&self.0, address_of(ip)) {
            (Network::V4 { ip: network, mask }, Some(IpAddr::V4(candidate))) => u32::from(candidate) & mask == *network,
            (Network::V6 { ip: network, mask }, Some(IpAddr::V6(candidate))) => u128::from(candidate) & mask == *network,
            _ => false,
        }
    }
}

/// IpAddrFunc - IP address function. It checks whether the value of the key in the given values is in an IP
/// network. The key is always AWSSourceIP.
#[derive(Clone, Debug, PartialEq)]
pub struct IpAddrFunc {
    pub n: Name,
    pub k: Key,
    pub values: Vec<IpNet>,
    pub negate: bool,
}

impl IpAddrFunc {
    fn eval(&self, values: &HashMap<String, Vec<String>>) -> bool {
        let rvalues = get_values_by_key(values, &self.k);
        let mut ips = Vec::new();
        for rvalue in rvalues.iter() {
            match parse_ip(rvalue) {
                Some(ip) => ips.push(ip),
                None => return false,
            }
        }
        ips.iter().any(|ip| self.values.iter().any(|net| net.includes(ip)))
    }

    /// evaluate - checks whether the IP address in values for AWSSourceIP falls in one of the networks.
    pub fn evaluate(&self, values: &HashMap<String, Vec<String>>) -> bool {
        let result = self.eval(values);
        if self.negate {
            return !result;
        }
        result
    }

    /// String - string representation (sorted network list).
    pub fn string(&self) -> String {
        let mut texts: Vec<String> = self.values.iter().map(IpNet::string).collect();
        texts.sort();
        format!("{}:{}:[{}]", self.n, self.k, texts.join(" "))
    }

    /// toMap - map representation of this function (the constructor accepts the one supported key only).
    pub fn to_map(&self) -> HashMap<Key, ValueSet> {
        HashMap::from([(self.k.clone(), new_value_set(self.values.iter().map(|network| Value::Str(network.string()))))])
    }
}

fn values_to_ip_nets(n: &str, values: &ValueSet) -> std::result::Result<Vec<IpNet>, String> {
    let mut nets = Vec::new();
    for value in values.0.iter() {
        let mut text = match value {
            Value::Str(text) => text.clone(),
            _ => return Err(format!("value {} must be string representation of CIDR for {} condition", value, n)),
        };
        // If you specify an IP address without the associated routing prefix, IAM uses the default prefix value of /32.
        if !text.contains('/') {
            text.push_str("/32");
        }
        nets.push(parse_cidr(&text).map_err(|_| format!("value {} must be CIDR string for {} condition", text, n))?);
    }
    Ok(nets)
}

fn new_ip_addr_func(n: &str, key: Key, values: Vec<IpNet>, negate: bool) -> std::result::Result<Function, String> {
    if !key.is(AWS_SOURCE_IP) {
        return Err(format!("only {} key is allowed for {} condition", AWS_SOURCE_IP, n));
    }
    Ok(Function::Ip(IpAddrFunc { n: Name::plain(n), k: key, values, negate }))
}

/// newIPAddressFunc - returns new IP address function.
pub fn parse_ip_address_func(key: Key, values: &ValueSet, _qualifier: &str) -> std::result::Result<Function, String> {
    let nets = values_to_ip_nets(IP_ADDRESS, values)?;
    new_ip_address_func(key, nets)
}

/// NewIPAddressFunc - returns new IP address function.
pub fn new_ip_address_func(key: Key, nets: Vec<IpNet>) -> std::result::Result<Function, String> {
    new_ip_addr_func(IP_ADDRESS, key, nets, false)
}

/// newNotIPAddressFunc - returns new Not IP address function.
pub fn parse_not_ip_address_func(key: Key, values: &ValueSet, _qualifier: &str) -> std::result::Result<Function, String> {
    let nets = values_to_ip_nets(NOT_IP_ADDRESS, values)?;
    new_not_ip_address_func(key, nets)
}

/// NewNotIPAddressFunc - returns new Not IP address function.
pub fn new_not_ip_address_func(key: Key, nets: Vec<IpNet>) -> std::result::Result<Function, String> {
    new_ip_addr_func(NOT_IP_ADDRESS, key, nets, true)
}
