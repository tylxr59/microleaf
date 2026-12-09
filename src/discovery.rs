//! Minimal mDNS browser for `_nanoleafapi._tcp`.
//!
//! Answers may come straight from the device or through an mDNS reflector
//! (e.g. a router), so the device IP is taken from A records, not the UDP
//! source address.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

pub const SERVICE: &str = "_nanoleafapi._tcp.local";
const MDNS: (Ipv4Addr, u16) = (Ipv4Addr::new(224, 0, 0, 251), 5353);

pub const T_A: u16 = 1;
pub const T_PTR: u16 = 12;
pub const T_TXT: u16 = 16;
pub const T_SRV: u16 = 33;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub instance: String,
    pub host: String,
    pub port: u16,
    pub ip: String,
    pub txt: BTreeMap<String, String>,
}

impl Found {
    pub fn name(&self) -> &str {
        self.instance.split("._nanoleafapi").next().unwrap_or(&self.instance)
    }

    pub fn model(&self) -> &str {
        self.txt.get("md").map(String::as_str).unwrap_or("")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RData {
    A(Ipv4Addr),
    Ptr(String),
    Srv { port: u16, target: String },
    Txt(BTreeMap<String, String>),
    Other,
}

/// A PTR query with the "unicast response" bit set.
pub fn query(name: &str) -> Vec<u8> {
    let mut q = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in name.split('.') {
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.push(0);
    q.extend_from_slice(&T_PTR.to_be_bytes());
    q.extend_from_slice(&0x8001u16.to_be_bytes());
    q
}

fn u16_at(buf: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*buf.get(off)?, *buf.get(off + 1)?]))
}

fn read_name(buf: &[u8], mut off: usize) -> Option<(String, usize)> {
    let mut labels = Vec::new();
    let mut end = None;
    for _ in 0..128 {
        let len = *buf.get(off)? as usize;
        if len == 0 {
            return Some((labels.join("."), end.unwrap_or(off + 1)));
        }
        if len & 0xC0 == 0xC0 {
            end.get_or_insert(off + 2);
            off = (u16_at(buf, off)? & 0x3FFF) as usize;
            continue;
        }
        labels.push(String::from_utf8_lossy(buf.get(off + 1..off + 1 + len)?).into_owned());
        off += 1 + len;
    }
    None // pointer loop
}

/// All answer/authority/additional records in an mDNS packet.
pub fn parse_records(buf: &[u8]) -> Option<Vec<(String, u16, RData)>> {
    let qd = u16_at(buf, 4)?;
    let total = u16_at(buf, 6)? as usize + u16_at(buf, 8)? as usize + u16_at(buf, 10)? as usize;
    let mut off = 12;
    for _ in 0..qd {
        off = read_name(buf, off)?.1 + 4;
    }
    let mut out = Vec::with_capacity(total);
    for _ in 0..total {
        let (name, o) = read_name(buf, off)?;
        let rtype = u16_at(buf, o)?;
        let rdlen = u16_at(buf, o + 8)? as usize;
        let start = o + 10;
        let rd = buf.get(start..start + rdlen)?;
        let data = match rtype {
            T_A if rdlen == 4 => RData::A(Ipv4Addr::new(rd[0], rd[1], rd[2], rd[3])),
            T_PTR => RData::Ptr(read_name(buf, start)?.0),
            T_SRV => RData::Srv { port: u16_at(rd, 4)?, target: read_name(buf, start + 6)?.0 },
            T_TXT => {
                let mut kv = BTreeMap::new();
                let mut i = 0;
                while i < rd.len() {
                    let len = rd[i] as usize;
                    let item = String::from_utf8_lossy(rd.get(i + 1..i + 1 + len)?).into_owned();
                    let (k, v) = item.split_once('=').unwrap_or((&item, ""));
                    kv.insert(k.to_string(), v.to_string());
                    i += 1 + len;
                }
                RData::Txt(kv)
            }
            _ => RData::Other,
        };
        out.push((name, rtype, data));
        off = start + rdlen;
    }
    Some(out)
}

/// Browse for Nanoleaf controllers for `timeout`.
pub fn discover(timeout: Duration) -> std::io::Result<Vec<Found>> {
    let sock = UdpSocket::bind(("0.0.0.0", 0))?;
    sock.set_multicast_ttl_v4(255)?;
    sock.set_read_timeout(Some(Duration::from_millis(300)))?;
    let q = query(SERVICE);
    let mut found: BTreeMap<String, Found> = BTreeMap::new();
    let mut hosts: BTreeMap<String, String> = BTreeMap::new();
    let deadline = Instant::now() + timeout;
    let mut next_send = Instant::now();
    let mut buf = [0u8; 9000];
    while Instant::now() < deadline {
        if Instant::now() >= next_send {
            // Sending can fail on hosts without a multicast route; keep listening.
            let _ = sock.send_to(&q, SocketAddr::from(MDNS));
            next_send = Instant::now() + Duration::from_secs(1);
        }
        let Ok((n, _src)) = sock.recv_from(&mut buf) else { continue };
        let Some(records) = parse_records(&buf[..n]) else { continue };
        for (name, _, data) in records {
            match data {
                RData::Ptr(inst) if name.eq_ignore_ascii_case(SERVICE) => {
                    found.entry(inst.clone()).or_insert_with(|| Found {
                        instance: inst,
                        port: 16021,
                        ..Default::default()
                    });
                }
                RData::Srv { port, target } => {
                    let f = found.entry(name.clone()).or_insert_with(|| Found { instance: name, ..Default::default() });
                    f.port = port;
                    f.host = target;
                }
                RData::Txt(kv) => found
                    .entry(name.clone())
                    .or_insert_with(|| Found { instance: name, ..Default::default() })
                    .txt
                    .extend(kv),
                RData::A(ip) => {
                    hosts.insert(name.to_lowercase(), ip.to_string());
                }
                _ => {}
            }
        }
        for f in found.values_mut() {
            if let Some(ip) = hosts.get(&f.host.to_lowercase()) {
                f.ip = ip.clone();
            }
        }
    }
    Ok(found.into_values().filter(|f| !f.ip.is_empty()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(n: &str) -> Vec<u8> {
        let mut v: Vec<u8> = n.split('.').flat_map(|l| std::iter::once(l.len() as u8).chain(l.bytes())).collect();
        v.push(0);
        v
    }

    fn rr(buf: &mut Vec<u8>, owner: &[u8], rtype: u16, rdata: &[u8]) {
        buf.extend_from_slice(owner);
        buf.extend_from_slice(&rtype.to_be_bytes());
        buf.extend_from_slice(&[0, 1, 0, 0, 0, 120]);
        buf.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        buf.extend_from_slice(rdata);
    }

    #[test]
    fn parses_compressed_response() {
        let mut buf = vec![0, 0, 0x84, 0, 0, 0, 0, 4, 0, 0, 0, 0];
        let svc_off = buf.len() as u16;
        // PTR rdata: "Shapes 1234" + pointer to the service name.
        let mut inst = vec![11];
        inst.extend_from_slice(b"Shapes 1234");
        inst.extend_from_slice(&(0xC000 | svc_off).to_be_bytes());
        let ptr_rdata_off = (buf.len() + name(SERVICE).len() + 10) as u16;
        rr(&mut buf, &name(SERVICE), T_PTR, &inst);
        let inst_ptr = (0xC000 | ptr_rdata_off).to_be_bytes();
        let host = name("Shapes-1234.local");
        let mut srv = vec![0, 0, 0, 0];
        srv.extend_from_slice(&16021u16.to_be_bytes());
        srv.extend_from_slice(&host);
        rr(&mut buf, &inst_ptr, T_SRV, &srv);
        rr(&mut buf, &inst_ptr, T_TXT, b"\x07md=NL42");
        rr(&mut buf, &host, T_A, &[192, 168, 1, 50]);

        let recs = parse_records(&buf).expect("parse");
        let data: Vec<_> = recs.into_iter().map(|(_, _, d)| d).collect();
        assert_eq!(data[0], RData::Ptr("Shapes 1234._nanoleafapi._tcp.local".into()));
        assert_eq!(data[1], RData::Srv { port: 16021, target: "Shapes-1234.local".into() });
        assert_eq!(data[2], RData::Txt(BTreeMap::from([("md".to_string(), "NL42".to_string())])));
        assert_eq!(data[3], RData::A(Ipv4Addr::new(192, 168, 1, 50)));
    }

    #[test]
    fn rejects_garbage_and_pointer_loops() {
        assert!(parse_records(&[0; 5]).is_none());
        let looped = [0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0xC0, 12];
        assert!(parse_records(&looped).is_none());
    }
}
