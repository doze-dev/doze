//! The standalone download's smoke test, as a Kafka client sees the broker: `smoke write ADDR` makes the topic `smoke`,
//! writes one record with acks=all and prints the partition's end offset; `smoke check ADDR N` says whether the end
//! offset is N. The release workflow runs it against the built binary on each target, Windows included, across a kill
//! and a restart, so the download is known to start, take a write, keep it and start again on that system.
//! Run: `cargo run -p doze-kafka --example smoke -- write 127.0.0.1:9092`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::print_stdout,
    clippy::print_stderr
)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::ExitCode;
use std::time::Duration;

use bytes::{Buf, Bytes};
use kafka_protocol::messages::create_topics_request::CreatableTopic;
use kafka_protocol::messages::list_offsets_request::{ListOffsetsPartition, ListOffsetsTopic};
use kafka_protocol::messages::produce_request::{PartitionProduceData, TopicProduceData};
use kafka_protocol::messages::{
    ApiKey, CreateTopicsRequest, CreateTopicsResponse, ListOffsetsRequest, ListOffsetsResponse,
    ProduceRequest, ProduceResponse, ResponseHeader, TopicName,
};
use kafka_protocol::protocol::{Decodable, Encodable, StrBytes};
use kafka_wire::batch::build::{BatchBuilder, Rec};
use kafka_wire::testing::{framed, request_payload};

const TOPIC: &str = "smoke";

fn call<Q: Encodable, A: Decodable>(addr: &str, key: ApiKey, version: i16, q: &Q) -> A {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    s.write_all(&framed(&request_payload(key, version, 1, Some("smoke"), q)))
        .unwrap();
    let mut len = [0; 4];
    s.read_exact(&mut len).unwrap();
    let mut body = vec![0; u32::from_be_bytes(len) as usize];
    s.read_exact(&mut body).unwrap();
    let mut body = Bytes::from(body);
    ResponseHeader::decode(&mut body, key.response_header_version(version)).unwrap();
    let a = A::decode(&mut body, version).unwrap();
    assert!(!body.has_remaining(), "{key:?} left bytes over");
    a
}

fn topic() -> TopicName {
    TopicName(StrBytes::from_static_str(TOPIC))
}

fn end_offset(addr: &str) -> i64 {
    let mut p = ListOffsetsPartition::default();
    p.partition_index = 0;
    p.timestamp = -1;
    let mut t = ListOffsetsTopic::default();
    t.name = topic();
    t.partitions.push(p);
    let mut q = ListOffsetsRequest::default();
    q.replica_id = kafka_protocol::messages::BrokerId(-1);
    q.topics.push(t);
    let a: ListOffsetsResponse = call(addr, ApiKey::ListOffsets, 1, &q);
    let p = &a.topics[0].partitions[0];
    assert_eq!(p.error_code, 0, "ListOffsets refused");
    p.offset
}

fn write(addr: &str) -> i64 {
    let mut t = CreatableTopic::default();
    t.name = topic();
    t.num_partitions = 1;
    t.replication_factor = 1;
    let mut q = CreateTopicsRequest::default();
    q.topics.push(t);
    q.timeout_ms = 10_000;
    let a: CreateTopicsResponse = call(addr, ApiKey::CreateTopics, 5, &q);
    // 36: TOPIC_ALREADY_EXISTS, from an earlier write.
    let code = a.topics[0].error_code;
    assert!(code == 0 || code == 36, "CreateTopics refused: {code}");
    let rec = Rec {
        key: Some(b"order".to_vec()),
        value: Some(b"placed".to_vec()),
        ..Rec::default()
    };
    let mut p = PartitionProduceData::default();
    p.records = Some(BatchBuilder::from_records(1_700_000_000_000, &[rec]).build());
    let mut d = TopicProduceData::default();
    d.name = topic();
    d.partition_data.push(p);
    let mut q = ProduceRequest::default();
    q.acks = -1;
    q.timeout_ms = 10_000;
    q.topic_data.push(d);
    let a: ProduceResponse = call(addr, ApiKey::Produce, 7, &q);
    let code = a.responses[0].partition_responses[0].error_code;
    assert_eq!(code, 0, "Produce refused: {code}");
    end_offset(addr)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["write", addr] => {
            println!("end offset {}", write(addr));
            ExitCode::SUCCESS
        }
        ["check", addr, want] => {
            let (got, want) = (end_offset(addr), want.parse::<i64>().unwrap());
            println!("end offset {got}, expected {want}");
            if got == want {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        _ => {
            eprintln!("usage: smoke write ADDR | smoke check ADDR N");
            ExitCode::from(2)
        }
    }
}
