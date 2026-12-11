//! The container engine a host hands a module (minor 4) across builds: a 2.3 host's instance reads in a 2.4 module
//! with no engine (it finds one itself), a 2.4 host's instance with an engine reads in a 2.3 module with everything
//! else intact, and the capability bit is the module's to set: a 2.3 module never sets it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::nothing;
use doze_module_proto::msg;
use doze_module_proto::msg::hello::caps;
use doze_module_proto::msg::instance::{
    Address, ContainerEngine, Dep, Granted, Instance, Toolchain,
};
use doze_module_proto::msg::value::Node;
use doze_module_proto::peer;
use minicbor::{Decode, Encode};
use std::collections::BTreeMap;

/// An instance as a 2.3 build has it: every field up to `dir`.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
struct Instance23 {
    #[n(0)]
    name: String,
    #[n(1)]
    engine: String,
    #[n(2)]
    version: String,
    #[n(3)]
    data_dir: String,
    #[n(4)]
    socket_dir: String,
    #[n(5)]
    spec: Node,
    #[n(6)]
    host: String,
    #[n(7)]
    #[cbor(default)]
    listeners: BTreeMap<String, Granted>,
    #[n(8)]
    #[cbor(default)]
    deps: Vec<Dep>,
    #[n(9)]
    toolchain: Option<Toolchain>,
    #[n(10)]
    #[cbor(default)]
    dir: String,
}

fn across<A: Encode<()>, B: for<'b> Decode<'b, ()>>(a: &A) -> B {
    msg::decode(&msg::encode(a).unwrap()).unwrap()
}

fn engine() -> ContainerEngine {
    ContainerEngine {
        socket: Address::Unix("/Users/me/.doze/containers/run/docker.sock".into()),
        api: "docker".into(),
        host_name: "aws.shop.doze".into(),
        owner: "aws/aws.shop".into(),
    }
}

#[test]
fn a_2_3_hosts_instance_reads_in_a_2_4_module_with_no_engine() {
    let new = common::instance();
    let old: Instance23 = across(&new);
    let read: Instance = across(&old);
    assert_eq!(read.containers, None, "the module finds an engine itself");
    assert_eq!(read, new);
}

#[test]
fn a_2_4_hosts_instance_reads_in_a_2_3_module_without_its_engine() {
    let mut new = common::instance();
    new.host = "aws.shop.doze".into();
    new.dir = "/code/shop".into();
    new.containers = Some(engine());
    let old: Instance23 = across(&new);
    assert_eq!(
        (old.name.as_str(), old.host.as_str(), old.dir.as_str()),
        ("e", "aws.shop.doze", "/code/shop")
    );
    let back: Instance = across(&new);
    assert_eq!(
        back.containers,
        Some(engine()),
        "a 2.4 module reads it whole"
    );
}

/// The bit reaches the host from a module that sets it, under the version both agree; an older module (2.3) never
/// sets it, so a new host hands it nothing.
#[tokio::test(flavor = "current_thread")]
async fn the_bit_is_the_modules_to_set() {
    for (minor, bits, asks) in [
        (4, caps::CONTAINERS | caps::CONSOLE, true),
        (3, caps::CONSOLE, false),
    ] {
        let (a, b) = doze_os::channel::pair().await.unwrap();
        let host = tokio::spawn(peer::accept_module(a, nothing(), None));
        let (_m, welcome) = peer::connect_host(b, common::hello(bits, minor), nothing())
            .await
            .unwrap();
        let (_h, hello) = host.await.unwrap().unwrap();
        assert_eq!(welcome.version.minor, minor);
        assert_eq!(hello.manifest.caps & caps::CONTAINERS != 0, asks, "{minor}");
    }
}
