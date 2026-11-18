//! IpAddress / NotIpAddress (ipaddrfunc.go) with the parts of Go's net package they use.
use super::*;
use std::net::IpAddr;
use std::str::FromStr;

/// IpNet - a net.IPNet: the (masked) network address and its mask, 4 or 16 bytes each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IpNet {
    pub ip: Vec<u8>,
    pub mask: Vec<u8>,
}

fn to_16(ip: &IpAddr) -> Vec<u8> {
    match ip {
        IpAddr::V4(a) => a.to_ipv6_mapped().octets().to_vec(),
        IpAddr::V6(a) => a.octets().to_vec(),
    }
}

/// to4 - net.IP.To4: the 4 byte form of an IPv4 or IPv4-mapped address.
fn to4(ip: &[u8]) -> Option<Vec<u8>> {
    if ip.len() == 4 {
        return Some(ip.to_vec());
    }
    if ip.len() == 16 && ip[..10].iter().all(|b| *b == 0) && ip[10] == 0xff && ip[11] == 0xff {
        return Some(ip[12..].to_vec());
    }
    None
}

/// parse_ip - net.ParseIP: Some(16 byte form) for an IPv4 dotted quad or an IPv6 address without zone.
pub fn parse_ip(text: &str) -> Option<Vec<u8>> {
    IpAddr::from_str(text).ok().map(|ip| to_16(&ip))
}

/// cidr_mask - net.CIDRMask(ones, bits).
fn cidr_mask(ones: usize, bits: usize) -> Vec<u8> {
    let mut m = vec![0u8; bits / 8];
    for i in 0..ones {
        m[i / 8] |= 0x80 >> (i % 8);
    }
    m
}

/// dtoi - net.dtoi: the leading decimal digits of s, their count and whether there were any (and not too many).
fn dtoi(text: &str) -> (usize, usize, bool) {
    const BIG: usize = 0xFFFFFF;
    let mut n = 0usize;
    let mut i = 0usize;
    for b in text.bytes() {
        if !b.is_ascii_digit() {
            break;
        }
        n = n * 10 + (b - b'0') as usize;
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
    let m = cidr_mask(n, bits);
    let ip16 = to_16(&ip);
    let masked: Vec<u8> = if bits == 32 {
        // an IPv4 address parsed by netip has its 4in6 form; IP.Mask(4 byte mask) takes the 4 byte form
        ip16[12..].iter().zip(m.iter()).map(|(a, b)| a & b).collect()
    } else {
        ip16.iter().zip(m.iter()).map(|(a, b)| a & b).collect()
    };
    Ok(IpNet { ip: masked, mask: m })
}

impl IpNet {
    /// String - net.IPNet.String(): "ip/ones" (the form used by the function's String and marshalling).
    pub fn string(&self) -> String {
        let Some((nn, m)) = self.number_and_mask() else {
            return "<nil>".to_string();
        };
        let ones = m.iter().map(|b| b.count_ones()).sum::<u32>();
        let ip = if nn.len() == 4 {
            format!("{}.{}.{}.{}", nn[0], nn[1], nn[2], nn[3])
        } else {
            let mut a = [0u8; 16];
            a.copy_from_slice(&nn);
            go_ipv6_string(&a)
        };
        format!("{}/{}", ip, ones)
    }

    /// Contains - net.IPNet.Contains.
    pub fn includes(&self, ip: &[u8]) -> bool {
        let Some((nn, m)) = self.number_and_mask() else {
            return false;
        };
        let ip = to4(ip).unwrap_or_else(|| ip.to_vec());
        if ip.len() != nn.len() {
            return false;
        }
        nn.iter().zip(ip.iter()).zip(m.iter()).all(|((a, b), m)| a & m == b & m)
    }

    fn number_and_mask(&self) -> Option<(Vec<u8>, Vec<u8>)> {
        let ip = match to4(&self.ip) {
            Some(v) => v,
            None => {
                if self.ip.len() != 16 {
                    return None;
                }
                self.ip.clone()
            }
        };
        let m = match (self.mask.len(), ip.len()) {
            (4, 4) | (16, 16) => self.mask.clone(),
            (16, 4) => self.mask[12..].to_vec(),
            _ => return None,
        };
        Some((ip, m))
    }
}

/// go_ipv6_string - net.IP.String() of a 16 byte address (callers pass addresses that are not IPv4-mapped: those
/// have been reduced to their four byte form by `number_and_mask`).
fn go_ipv6_string(a: &[u8; 16]) -> String {
    std::net::Ipv6Addr::from(*a).to_string()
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
        for s in rvalues.iter() {
            match parse_ip(s) {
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
        let mut v: Vec<String> = self.values.iter().map(IpNet::string).collect();
        v.sort();
        format!("{}:{}:[{}]", self.n, self.k, v.join(" "))
    }

    /// toMap - map representation of this function.
    pub fn to_map(&self) -> HashMap<Key, ValueSet> {
        let mut m = HashMap::new();
        if self.k.is_valid() {
            m.insert(self.k.clone(), new_value_set(self.values.iter().map(|v| Value::Str(v.string()))));
        }
        m
    }
}

fn values_to_ip_nets(n: &str, values: &ValueSet) -> std::result::Result<Vec<IpNet>, String> {
    let mut nets = Vec::new();
    for v in values.0.iter() {
        let mut s = match v {
            Value::Str(s) => s.clone(),
            _ => return Err(format!("value {} must be string representation of CIDR for {} condition", v, n)),
        };
        // If you specify an IP address without the associated routing prefix, IAM uses the default prefix value of /32.
        if !s.contains('/') {
            s.push_str("/32");
        }
        nets.push(parse_cidr(&s).map_err(|_| format!("value {} must be CIDR string for {} condition", s, n))?);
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
