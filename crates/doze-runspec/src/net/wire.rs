use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use super::names::{Answer, Question};

/// The largest DNS message this codec sends over UDP. It never announces EDNS, so the classic limit holds.
pub const MAX_UDP: usize = 512;
/// The largest DNS message there can be (the TCP length prefix is 16 bits).
pub const MAX_TCP: usize = 65_535;

const HEADER: usize = 12;
const TYPE_A: u16 = 1;
const TYPE_PTR: u16 = 12;
const TYPE_AAAA: u16 = 28;
const TYPE_OPT: u16 = 41;
const CLASS_IN: u16 = 1;
const FLAG_RESPONSE: u16 = 0x8000;
const FLAG_TRUNCATED: u16 = 0x0200;
const FLAG_RECURSION_DESIRED: u16 = 0x0100;
const FLAG_RECURSION_AVAILABLE: u16 = 0x0080;

/// A packet that is not a question this codec can read. If the id could be read it is here, so that the server
/// can still answer with a format error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Malformed {
    /// The id of the message, if the packet had at least two bytes.
    pub id: Option<u16>,
}

/// The result code of a response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rcode {
    /// The question was answered (perhaps with no records).
    NoError = 0,
    /// The question could not be read.
    FormErr = 1,
    /// The server failed.
    ServFail = 2,
    /// The name does not exist.
    NxDomain = 3,
    /// The kind of request is not supported.
    NotImp = 4,
    /// The server will not answer.
    Refused = 5,
}

/// One DNS question, as read from a packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    /// The message id, to be echoed.
    pub id: u16,
    /// The operation; 0 is a standard query, the only one this codec answers.
    pub opcode: u8,
    /// Whether the client asked for recursion (echoed).
    pub recursion_desired: bool,
    /// The name asked about, dotted, without the final dot, in the case the client wrote. Bytes that are not
    /// printable ASCII are shown as `?`, so such a name matches nothing and is forwarded.
    pub name: String,
    /// The record type (1 is A, 28 is AAAA, 12 is PTR).
    pub qtype: u16,
    /// The class (1 is IN).
    pub qclass: u16,
    /// The largest UDP answer the client says it takes (512 without EDNS). Informational: answers built here stay
    /// within [`MAX_UDP`].
    pub udp_size: u16,
    /// The question section exactly as it was sent, to be echoed byte for byte.
    question: Vec<u8>,
}

fn u16_at(packet: &[u8], at: usize) -> Option<u16> {
    let bytes = packet.get(at..at.checked_add(2)?)?;
    Some(u16::from_be_bytes([*bytes.first()?, *bytes.get(1)?]))
}

/// Reads a name at `start`. Returns the dotted name and the offset just past it in the packet (past the first
/// pointer, if the name was compressed).
fn read_name(packet: &[u8], start: usize) -> Option<(String, usize)> {
    let (mut at, mut end, mut hops, mut wire_len) = (start, None, 0, 1usize);
    let mut labels: Vec<String> = Vec::new();
    loop {
        let len = usize::from(*packet.get(at)?);
        match len >> 6 {
            0 if len == 0 => break,
            0 => {
                let label = packet.get(at + 1..at + 1 + len)?;
                wire_len += len + 1;
                if wire_len > 255 {
                    return None;
                }
                let printable = |b: &u8| b.is_ascii_graphic() && *b != b'.';
                labels.push(
                    label
                        .iter()
                        .map(|b| if printable(b) { char::from(*b) } else { '?' })
                        .collect(),
                );
                at += len + 1;
            }
            3 => {
                let target = usize::from(u16_at(packet, at)? & 0x3fff);
                hops += 1;
                // A pointer must go backwards, and only so many times: no loops.
                if target >= at || hops > 16 {
                    return None;
                }
                end.get_or_insert(at + 2);
                at = target;
            }
            _ => return None,
        }
    }
    Some((labels.join("."), end.unwrap_or(at + 1)))
}

/// Reads one DNS query: a header, exactly one question, and optionally an EDNS record after it.
///
/// # Errors
/// Anything else: too short, a response, no question or several, a name that runs off the packet or loops.
pub fn parse_query(packet: &[u8]) -> Result<Query, Malformed> {
    let id = u16_at(packet, 0);
    let bad = Malformed { id };
    let read = || -> Option<Query> {
        let flags = u16_at(packet, 2)?;
        let (questions, additional) = (u16_at(packet, 4)?, u16_at(packet, 10)?);
        if flags & FLAG_RESPONSE != 0 || questions != 1 || packet.len() > MAX_TCP {
            return None;
        }
        let (name, after_name) = read_name(packet, HEADER)?;
        let (qtype, qclass) = (u16_at(packet, after_name)?, u16_at(packet, after_name + 2)?);
        let end = after_name + 4;
        Some(Query {
            id: id?,
            opcode: u8::try_from((flags >> 11) & 0xf).ok()?,
            recursion_desired: flags & FLAG_RECURSION_DESIRED != 0,
            name,
            qtype,
            qclass,
            udp_size: edns_size(packet, end, additional).unwrap_or(512),
            question: packet.get(HEADER..end)?.to_vec(),
        })
    };
    read().ok_or(bad)
}

/// The UDP size of an OPT record right after the question, if the first additional record is one.
fn edns_size(packet: &[u8], at: usize, additional: u16) -> Option<u16> {
    if additional == 0 || *packet.get(at)? != 0 || u16_at(packet, at + 1)? != TYPE_OPT {
        return None;
    }
    u16_at(packet, at + 3).map(|size| size.max(512))
}

impl Query {
    /// What is being asked, for [`super::names::answer`]. A PTR question for a name that is not an address under
    /// `in-addr.arpa` or `ip6.arpa`, another class, or another type is [`Question::Other`].
    #[must_use]
    pub fn question(&self) -> Question {
        match (self.qclass, self.qtype) {
            (CLASS_IN, TYPE_A) => Question::A(self.name.clone()),
            (CLASS_IN, TYPE_AAAA) => Question::Aaaa(self.name.clone()),
            (CLASS_IN, TYPE_PTR) => match from_arpa(&self.name) {
                Some(address) => Question::Ptr(address),
                None => Question::Other(self.name.clone()),
            },
            _ => Question::Other(self.name.clone()),
        }
    }
}

/// The address a reverse-lookup name stands for: `3.0.19.172.in-addr.arpa` is 172.19.0.3.
#[must_use]
pub fn from_arpa(name: &str) -> Option<IpAddr> {
    let lower = name.trim_end_matches('.').to_ascii_lowercase();
    if let Some(rest) = lower.strip_suffix(".in-addr.arpa") {
        let parts: Vec<u8> = rest
            .split('.')
            .map(|p| p.parse().ok().filter(|_| p.len() <= 3))
            .collect::<Option<_>>()?;
        return match parts.as_slice() {
            [d, c, b, a] => Some(IpAddr::V4(Ipv4Addr::new(*a, *b, *c, *d))),
            _ => None,
        };
    }
    let rest = lower.strip_suffix(".ip6.arpa")?;
    let nibbles: Vec<u128> = rest
        .split('.')
        .map(|p| u128::from_str_radix(p, 16).ok().filter(|_| p.len() == 1))
        .collect::<Option<_>>()?;
    (nibbles.len() == 32).then(|| {
        let value = nibbles
            .iter()
            .rev()
            .fold(0u128, |all, nibble| (all << 4) | nibble);
        IpAddr::V6(Ipv6Addr::from(value))
    })
}

/// The reverse-lookup name of an address.
#[must_use]
pub fn to_arpa(address: IpAddr) -> String {
    match address {
        IpAddr::V4(v4) => {
            let [a, b, c, d] = v4.octets();
            format!("{d}.{c}.{b}.{a}.in-addr.arpa")
        }
        IpAddr::V6(v6) => {
            let hex = format!("{:032x}", u128::from(v6));
            let nibbles: Vec<String> = hex.chars().rev().map(String::from).collect();
            format!("{}.ip6.arpa", nibbles.join("."))
        }
    }
}

/// What a record carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordData {
    /// An IPv4 address.
    A(Ipv4Addr),
    /// An IPv6 address.
    Aaaa(Ipv6Addr),
    /// A name, for a reverse lookup.
    Ptr(String),
}

/// One answer record, for the name that was asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// Seconds a client may keep it.
    pub ttl: u32,
    /// The data.
    pub data: RecordData,
}

/// Writes names with compression: a suffix that is already in the message is written as a pointer to it.
struct Writer {
    out: Vec<u8>,
    seen: Vec<(String, u16)>,
}

impl Writer {
    fn name(&mut self, name: &str) {
        let labels: Vec<&str> = name.split('.').filter(|l| !l.is_empty()).collect();
        for (at, label) in labels.iter().enumerate() {
            let suffix = labels
                .get(at..)
                .unwrap_or_default()
                .join(".")
                .to_ascii_lowercase();
            if let Some((_, offset)) = self.seen.iter().find(|(known, _)| *known == suffix) {
                self.out.extend((0xc000 | offset).to_be_bytes());
                return;
            }
            if let Ok(offset) = u16::try_from(self.out.len())
                && offset < 0x4000
            {
                self.seen.push((suffix, offset));
            }
            let bytes = label
                .as_bytes()
                .get(..label.len().min(63))
                .unwrap_or_default();
            self.out.push(u8::try_from(bytes.len()).unwrap_or(0));
            self.out.extend(bytes);
        }
        self.out.push(0);
    }

    fn record(&mut self, record: &Record) {
        // The owner is always the name asked about, which starts right after the header.
        self.out.extend(0xc00c_u16.to_be_bytes());
        let (kind, data) = match &record.data {
            RecordData::A(_) => (TYPE_A, None),
            RecordData::Aaaa(_) => (TYPE_AAAA, None),
            RecordData::Ptr(name) => (TYPE_PTR, Some(name)),
        };
        self.out.extend(kind.to_be_bytes());
        self.out.extend(CLASS_IN.to_be_bytes());
        self.out.extend(record.ttl.to_be_bytes());
        let length_at = self.out.len();
        self.out.extend([0, 0]);
        match (&record.data, data) {
            (RecordData::A(v4), _) => self.out.extend(v4.octets()),
            (RecordData::Aaaa(v6), _) => self.out.extend(v6.octets()),
            (RecordData::Ptr(_), Some(name)) => self.name(name),
            (RecordData::Ptr(_), None) => {}
        }
        let length = u16::try_from(self.out.len() - length_at - 2)
            .unwrap_or(0)
            .to_be_bytes();
        if let Some(slot) = self.out.get_mut(length_at..length_at + 2) {
            slot.copy_from_slice(&length);
        }
    }
}

/// Builds the response to `query`: its question echoed, then as many of `answers` as fit in `max_len` bytes
/// ([`MAX_UDP`] over UDP, [`MAX_TCP`] over TCP). If not all fit, the truncation flag is set and whole records
/// are left out, never part of one. Names in answers are compressed.
#[must_use]
pub fn build_response(query: &Query, rcode: Rcode, answers: &[Record], max_len: usize) -> Vec<u8> {
    let max_len = max_len.clamp(HEADER + query.question.len(), MAX_TCP);
    let mut writer = Writer {
        out: Vec::with_capacity(MAX_UDP),
        seen: Vec::new(),
    };
    writer.out.extend([0; HEADER]);
    // Registering the question's name lets PTR targets share its suffixes; a question that was itself compressed
    // (nobody sends one) is echoed as it is and simply not shared.
    let plain = query.question.len() == query.name.len() + 2 + 4 || query.name.is_empty();
    if plain && !query.name.is_empty() {
        writer.name(&query.name);
        writer.out.truncate(HEADER);
    }
    writer.out.extend(&query.question);
    let (mut written, mut truncated) = (0u16, false);
    for record in answers {
        let before = writer.out.len();
        let known = writer.seen.len();
        writer.record(record);
        if writer.out.len() > max_len || written == u16::MAX {
            writer.out.truncate(before);
            writer.seen.truncate(known);
            truncated = true;
            break;
        }
        written += 1;
    }
    let mut flags =
        FLAG_RESPONSE | FLAG_RECURSION_AVAILABLE | (u16::from(query.opcode) << 11) | rcode as u16;
    if query.recursion_desired {
        flags |= FLAG_RECURSION_DESIRED;
    }
    if truncated {
        flags |= FLAG_TRUNCATED;
    }
    let header = [query.id, flags, 1, written, 0, 0];
    for (slot, value) in writer.out.chunks_mut(2).zip(header) {
        slot.copy_from_slice(&value.to_be_bytes());
    }
    writer.out
}

/// The response to a packet that could not be read: a bare header with the id (0 if even that was missing).
#[must_use]
pub fn error_response(malformed: Malformed, rcode: Rcode) -> Vec<u8> {
    let flags = FLAG_RESPONSE | rcode as u16;
    let header = [malformed.id.unwrap_or(0), flags, 0, 0, 0, 0];
    header
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect()
}

/// Turns the resolver's answer into a response code and records, or `None` when the question is to be passed on
/// to another server as it came. `ttl` is what Docker uses for container names: 600 seconds.
#[must_use]
pub fn reply_for(answer: &Answer, ttl: u32) -> Option<(Rcode, Vec<Record>)> {
    let records =
        |data: Vec<RecordData>| data.into_iter().map(|data| Record { ttl, data }).collect();
    match answer {
        Answer::Forward => None,
        Answer::NxDomain => Some((Rcode::NxDomain, Vec::new())),
        Answer::ServFail => Some((Rcode::ServFail, Vec::new())),
        Answer::NoData => Some((Rcode::NoError, Vec::new())),
        Answer::Names(names) => Some((
            Rcode::NoError,
            records(names.iter().cloned().map(RecordData::Ptr).collect()),
        )),
        Answer::Addresses(addresses) => {
            let data = addresses.iter().map(|address| match address {
                IpAddr::V4(v4) => RecordData::A(*v4),
                IpAddr::V6(v6) => RecordData::Aaaa(*v6),
            });
            Some((Rcode::NoError, records(data.collect())))
        }
    }
}

/// A standard query for `name`, as a client would send it. For tests of a server built on this codec.
#[must_use]
pub fn encode_query(id: u16, name: &str, qtype: u16) -> Vec<u8> {
    let mut writer = Writer {
        out: Vec::new(),
        seen: Vec::new(),
    };
    for value in [id, FLAG_RECURSION_DESIRED, 1, 0, 0, 0] {
        writer.out.extend(value.to_be_bytes());
    }
    writer.name(name);
    writer.out.extend(qtype.to_be_bytes());
    writer.out.extend(CLASS_IN.to_be_bytes());
    writer.out
}
