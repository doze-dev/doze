//! The DNS wire codec: questions read, answers written with compression, and the 512-byte rule.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::net::IpAddr;

use doze_runspec::net::{
    Answer, MAX_TCP, MAX_UDP, Malformed, Question, Rcode, Record, RecordData, TTL, build_response,
    encode_query, error_response, from_arpa, parse_query, reply_for, to_arpa,
};

/// A small reader of responses, written apart from the codec: header, then every answer with its name followed
/// through any compression pointers.
#[derive(Debug, PartialEq)]
struct Response {
    id: u16,
    flags: u16,
    answers: Vec<(String, u16, u32, Vec<u8>)>,
}

fn name_at(packet: &[u8], mut at: usize) -> (String, usize) {
    let (mut labels, mut after, mut hops) = (Vec::new(), None, 0);
    loop {
        let len = usize::from(packet[at]);
        if len == 0 {
            return (labels.join("."), after.unwrap_or(at + 1));
        }
        if len >= 0xc0 {
            after.get_or_insert(at + 2);
            at = ((len & 0x3f) << 8) | usize::from(packet[at + 1]);
            hops += 1;
            assert!(hops < 20, "pointer loop");
        } else {
            labels.push(String::from_utf8(packet[at + 1..at + 1 + len].to_vec()).unwrap());
            at += len + 1;
        }
    }
}

fn read(packet: &[u8]) -> Response {
    let word = |at: usize| u16::from_be_bytes([packet[at], packet[at + 1]]);
    assert_eq!(word(4), 1, "one question");
    let (_, mut at) = name_at(packet, 12);
    at += 4;
    let mut answers = Vec::new();
    for _ in 0..word(6) {
        let (name, after) = name_at(packet, at);
        let kind = word(after);
        let ttl = u32::from_be_bytes([
            packet[after + 4],
            packet[after + 5],
            packet[after + 6],
            packet[after + 7],
        ]);
        let len = usize::from(word(after + 8));
        let data = &packet[after + 10..after + 10 + len];
        let shown = if kind == 12 {
            name_at(packet, after + 10).0.into_bytes()
        } else {
            data.to_vec()
        };
        answers.push((name, kind, ttl, shown));
        at = after + 10 + len;
    }
    assert_eq!(at, packet.len(), "nothing after the answers");
    Response {
        id: word(0),
        flags: word(2),
        answers,
    }
}

fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

#[test]
fn a_question_is_read_and_echoed() {
    let packet = encode_query(0xbeef, "Web.MyNet", 1);
    let query = parse_query(&packet).unwrap();
    assert_eq!(
        (
            query.id,
            query.name.as_str(),
            query.qtype,
            query.qclass,
            query.udp_size
        ),
        (0xbeef, "Web.MyNet", 1, 1, 512)
    );
    assert!(query.recursion_desired);
    assert_eq!(query.question(), Question::A("Web.MyNet".into()));
    let (rcode, records) = reply_for(
        &Answer::Addresses(vec![ip("172.19.0.2"), ip("172.19.0.3")]),
        TTL,
    )
    .unwrap();
    let response = build_response(&query, rcode, &records, MAX_UDP);
    // The question comes back byte for byte (case included), and each answer's name is a two-byte pointer to it.
    assert_eq!(&response[12..packet.len()], &packet[12..]);
    assert_eq!(response.len(), packet.len() + 2 * (2 + 10 + 4));
    let seen = read(&response);
    assert_eq!((seen.id, seen.flags), (0xbeef, 0x8180));
    assert_eq!(
        seen.answers,
        [
            ("Web.MyNet".into(), 1, 600, vec![172, 19, 0, 2]),
            ("Web.MyNet".into(), 1, 600, vec![172, 19, 0, 3])
        ]
    );
}

#[test]
fn every_kind_of_answer() {
    let ask = |name: &str, qtype: u16, answer: &Answer| {
        let query = parse_query(&encode_query(7, name, qtype)).unwrap();
        let (rcode, records) = reply_for(answer, 600).unwrap();
        read(&build_response(&query, rcode, &records, MAX_UDP))
    };
    let six = ask("db", 28, &Answer::Addresses(vec![ip("fd00:77::50")]));
    assert_eq!(six.answers[0].1, 28);
    assert_eq!(six.answers[0].3.len(), 16);
    let reverse = ask(
        &to_arpa(ip("172.19.0.3")),
        12,
        &Answer::Names(vec!["db.mynet".into()]),
    );
    assert_eq!(
        reverse.answers,
        [(
            "3.0.19.172.in-addr.arpa".into(),
            12,
            600,
            b"db.mynet".to_vec()
        )]
    );
    assert_eq!(ask("nope", 1, &Answer::NxDomain).flags & 0xf, 3);
    assert_eq!(ask("nope", 1, &Answer::ServFail).flags & 0xf, 2);
    assert_eq!(
        (
            ask("db", 28, &Answer::NoData).flags & 0xf,
            ask("db", 28, &Answer::NoData).answers.len()
        ),
        (0, 0)
    );
    assert_eq!(reply_for(&Answer::Forward, 600), None);
}

#[test]
fn names_in_answers_are_compressed() {
    let query = parse_query(&encode_query(1, "4.3.2.1.in-addr.arpa", 12)).unwrap();
    let records: Vec<Record> = ["a.example.test", "b.example.test", "example.test"]
        .iter()
        .map(|name| Record {
            ttl: 1,
            data: RecordData::Ptr((*name).into()),
        })
        .collect();
    let response = build_response(&query, Rcode::NoError, &records, MAX_UDP);
    let seen = read(&response);
    let names: Vec<String> = seen
        .answers
        .iter()
        .map(|a| String::from_utf8(a.3.clone()).unwrap())
        .collect();
    assert_eq!(names, ["a.example.test", "b.example.test", "example.test"]);
    // "example.test" is written once: the second name is one label and a pointer, the third a pointer alone.
    let lengths: Vec<usize> = {
        let mut at = 12 + query.name.len() + 2 + 4;
        (0..3)
            .map(|_| {
                let len = usize::from(u16::from_be_bytes([response[at + 10], response[at + 11]]));
                at += 12 + len;
                len
            })
            .collect()
    };
    assert_eq!(lengths, [1 + 1 + 1 + 7 + 1 + 4 + 1, 1 + 1 + 2, 2]);
}

#[test]
fn an_answer_too_long_for_udp_is_cut_at_a_record_and_flagged() {
    let query = parse_query(&encode_query(9, "svc", 1)).unwrap();
    let records: Vec<Record> = (0..200u8)
        .map(|n| Record {
            ttl: 5,
            data: RecordData::A([10, 0, 0, n].into()),
        })
        .collect();
    let udp = build_response(&query, Rcode::NoError, &records, MAX_UDP);
    assert!(udp.len() <= 512, "{}", udp.len());
    let seen = read(&udp);
    assert_eq!(seen.flags & 0x0200, 0x0200, "TC is set");
    assert_eq!(seen.answers.len(), (512 - 12 - 9) / 16);
    let tcp = read(&build_response(&query, Rcode::NoError, &records, MAX_TCP));
    assert_eq!((tcp.flags & 0x0200, tcp.answers.len()), (0, 200));
    let fits = read(&build_response(
        &query,
        Rcode::NoError,
        &records[..30],
        MAX_UDP,
    ));
    assert_eq!((fits.flags & 0x0200, fits.answers.len()), (0, 30));
}

#[test]
fn what_is_not_a_question_is_refused_and_can_still_be_answered() {
    assert_eq!(parse_query(&[]), Err(Malformed { id: None }));
    assert_eq!(parse_query(&[0x12]), Err(Malformed { id: None }));
    assert_eq!(
        parse_query(&[0x12, 0x34, 0, 0]),
        Err(Malformed { id: Some(0x1234) })
    );
    let mut response = encode_query(5, "x", 1);
    response[2] |= 0x80;
    assert_eq!(parse_query(&response), Err(Malformed { id: Some(5) }));
    let mut two = encode_query(5, "x", 1);
    two[5] = 2;
    assert!(parse_query(&two).is_err());
    let mut cut = encode_query(5, "example.com", 1);
    cut.truncate(20);
    assert!(parse_query(&cut).is_err());
    // A name that points at itself.
    let looping = [0, 5, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0xc0, 12, 0, 1, 0, 1];
    assert!(parse_query(&looping).is_err());
    let reply = error_response(Malformed { id: Some(0x1234) }, Rcode::FormErr);
    assert_eq!(reply, [0x12, 0x34, 0x80, 0x01, 0, 0, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn edns_and_other_questions() {
    let mut packet = encode_query(3, "db", 255);
    packet[11] = 1;
    packet.extend([0, 0, 41, 0x10, 0x00, 0, 0, 0, 0, 0, 0]);
    let query = parse_query(&packet).unwrap();
    assert_eq!(query.udp_size, 4096);
    assert_eq!(query.question(), Question::Other("db".into()));
    // The answer does not announce EDNS, so it keeps to 512 bytes whatever the client offered.
    let records: Vec<Record> = (0..100u8)
        .map(|n| Record {
            ttl: 5,
            data: RecordData::A([10, 0, 0, n].into()),
        })
        .collect();
    assert!(build_response(&query, Rcode::NoError, &records, MAX_UDP).len() <= 512);
    let weird = parse_query(&encode_query(3, "caf\u{e9}.test", 1)).unwrap();
    assert_eq!(weird.name, "caf??.test");
}

#[test]
fn reverse_names() {
    assert_eq!(to_arpa(ip("172.19.0.3")), "3.0.19.172.in-addr.arpa");
    assert_eq!(
        from_arpa("3.0.19.172.IN-ADDR.ARPA."),
        Some(ip("172.19.0.3"))
    );
    let six = ip("fd00:77::50");
    assert_eq!(to_arpa(six).len(), 32 * 2 + 8);
    assert_eq!(from_arpa(&to_arpa(six)), Some(six));
    for bad in [
        "",
        "in-addr.arpa",
        "1.2.3.in-addr.arpa",
        "256.0.0.1.in-addr.arpa",
        "a.b.c.d.in-addr.arpa",
        "1.ip6.arpa",
        "web.mynet",
    ] {
        assert_eq!(from_arpa(bad), None, "{bad}");
    }
    let query = parse_query(&encode_query(1, "3.0.19.172.in-addr.arpa", 12)).unwrap();
    assert_eq!(query.question(), Question::Ptr(ip("172.19.0.3")));
    let not_an_address = parse_query(&encode_query(1, "web.mynet", 12)).unwrap();
    assert_eq!(
        not_an_address.question(),
        Question::Other("web.mynet".into())
    );
}
