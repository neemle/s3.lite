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
        IpAddr::V4(address) => address.to_ipv6_mapped().octets().to_vec(),
        IpAddr::V6(address) => address.octets().to_vec(),
    }
}

/// to4 - net.IP.To4: the 4 byte form of an IPv4 or IPv4-mapped address.
fn to4(ip: &[u8]) -> Option<Vec<u8>> {
    if ip.len() == 4 {
        return Some(ip.to_vec());
    }
    if ip.len() == 16 && ip[..10].iter().all(|byte| *byte == 0) && ip[10] == 0xff && ip[11] == 0xff {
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
    let mut mask = vec![0u8; bits / 8];
    for i in 0..ones {
        mask[i / 8] |= 0x80 >> (i % 8);
    }
    mask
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
    let mask_bytes = cidr_mask(n, bits);
    let ip16 = to_16(&ip);
    let masked: Vec<u8> = if bits == 32 {
        // an IPv4 address parsed by netip has its 4in6 form; IP.Mask(4 byte mask) takes the 4 byte form
        ip16[12..].iter().zip(mask_bytes.iter()).map(|(ip_byte, mask_byte)| ip_byte & mask_byte).collect()
    } else {
        ip16.iter().zip(mask_bytes.iter()).map(|(ip_byte, mask_byte)| ip_byte & mask_byte).collect()
    };
    Ok(IpNet { ip: masked, mask: mask_bytes })
}

impl IpNet {
    /// String - net.IPNet.String(): "ip/ones" (the form used by the function's String and marshalling).
    pub fn string(&self) -> String {
        let Some((nn, mask)) = self.number_and_mask() else {
            return "<nil>".to_string();
        };
        let ones = mask.iter().map(|byte| byte.count_ones()).sum::<u32>();
        let ip = if nn.len() == 4 {
            format!("{}.{}.{}.{}", nn[0], nn[1], nn[2], nn[3])
        } else {
            let mut address = [0u8; 16];
            address.copy_from_slice(&nn);
            go_ipv6_string(&address)
        };
        format!("{}/{}", ip, ones)
    }

    /// Contains - net.IPNet.Contains.
    pub fn includes(&self, ip: &[u8]) -> bool {
        let Some((nn, mask)) = self.number_and_mask() else {
            return false;
        };
        let ip = to4(ip).unwrap_or_else(|| ip.to_vec());
        if ip.len() != nn.len() {
            return false;
        }
        nn.iter().zip(ip.iter()).zip(mask.iter()).all(|((network_byte, ip_byte), mask)| network_byte & mask == ip_byte & mask)
    }

    fn number_and_mask(&self) -> Option<(Vec<u8>, Vec<u8>)> {
        let ip = match to4(&self.ip) {
            Some(ipv4) => ipv4,
            None => {
                if self.ip.len() != 16 {
                    return None;
                }
                self.ip.clone()
            }
        };
        let mask = match (self.mask.len(), ip.len()) {
            (4, 4) | (16, 16) => self.mask.clone(),
            (16, 4) => self.mask[12..].to_vec(),
            _ => return None,
        };
        Some((ip, mask))
    }
}

/// go_ipv6_string - net.IP.String() of a 16 byte address (callers pass addresses that are not IPv4-mapped: those
/// have been reduced to their four byte form by `number_and_mask`).
fn go_ipv6_string(address: &[u8; 16]) -> String {
    std::net::Ipv6Addr::from(*address).to_string()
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

    /// toMap - map representation of this function.
    pub fn to_map(&self) -> HashMap<Key, ValueSet> {
        let mut values = HashMap::new();
        if self.k.is_valid() {
            values.insert(self.k.clone(), new_value_set(self.values.iter().map(|network| Value::Str(network.string()))));
        }
        values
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
