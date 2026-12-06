//! The generated files (`/etc/hosts`, `/etc/hostname`, `/etc/resolv.conf`), byte for byte.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::net::IpAddr;

use doze_runspec::{
    DnsOverrides, HostsInputs, hostname_file, hosts_file, parse_extra_host, parse_resolv_conf,
    resolv_conf_file,
};

fn ips(list: &[&str]) -> Vec<IpAddr> {
    list.iter().map(|s| s.parse().unwrap()).collect()
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap()
}

#[test]
fn hosts_of_a_bridge_container() {
    let got = hosts_file(HostsInputs {
        hostname: "3f2a1b4c5d6e",
        domainname: "",
        addresses: &ips(&["172.17.0.2"]),
        extra_hosts: &[],
        host_gateway: &[],
        desktop_names: false,
        ipv6: true,
    })
    .unwrap();
    assert_eq!(
        text(got),
        "127.0.0.1\tlocalhost\n\
         ::1\tlocalhost ip6-localhost ip6-loopback\n\
         fe00::\tip6-localnet\n\
         ff00::\tip6-mcastprefix\n\
         ff02::1\tip6-allnodes\n\
         ff02::2\tip6-allrouters\n\
         172.17.0.2\t3f2a1b4c5d6e\n"
    );
}

#[test]
fn hosts_with_extra_hosts_gateway_and_a_domain() {
    let got = hosts_file(HostsInputs {
        hostname: "web",
        domainname: "example.test",
        addresses: &ips(&["172.18.0.3", "fd00::3"]),
        extra_hosts: &strings(&[
            "db:10.0.0.5",
            "host.docker.internal:host-gateway",
            "six=[::1]",
        ]),
        host_gateway: &ips(&["192.168.65.254"]),
        desktop_names: true,
        ipv6: false,
    })
    .unwrap();
    assert_eq!(
        text(got),
        "127.0.0.1\tlocalhost\n\
         10.0.0.5\tdb\n\
         192.168.65.254\thost.docker.internal\n\
         ::1\tsix\n\
         192.168.65.254\tgateway.docker.internal\n\
         172.18.0.3\tweb.example.test web\n"
    );
}

#[test]
fn hosts_errors_and_hostname() {
    let inputs = |extra: &'static [String]| HostsInputs {
        hostname: "h",
        domainname: "",
        addresses: &[],
        extra_hosts: extra,
        host_gateway: &[],
        desktop_names: true,
        ipv6: false,
    };
    assert_eq!(
        text(hosts_file(inputs(&[])).unwrap()),
        "127.0.0.1\tlocalhost\n"
    );
    let gateway: &'static [String] = Box::leak(Box::new([String::from("x:host-gateway")]));
    assert_eq!(
        hosts_file(inputs(gateway)).unwrap_err().to_string(),
        "unable to derive the IP value for host-gateway"
    );
    assert_eq!(
        parse_extra_host("nocolon").unwrap_err().to_string(),
        "bad format for add-host: \"nocolon\""
    );
    assert_eq!(
        parse_extra_host(":1.2.3.4").unwrap_err().to_string(),
        "bad format for add-host: \":1.2.3.4\""
    );
    assert_eq!(
        parse_extra_host("a:b").unwrap_err().to_string(),
        "invalid IP address in add-host: \"b\""
    );
    assert_eq!(
        parse_extra_host("v6:::1").unwrap(),
        ("v6".to_owned(), "::1".to_owned())
    );
    assert_eq!(hostname_file("web"), b"web\n");
}

#[test]
fn resolv_conf_from_a_systemd_resolved_host_falls_back() {
    let host = b"# This is /run/systemd/resolve/stub-resolv.conf\nnameserver 127.0.0.53\noptions edns0 trust-ad\nsearch lan\n";
    let got = resolv_conf_file(host, DnsOverrides::default(), false).unwrap();
    assert_eq!(
        text(got),
        "nameserver 8.8.8.8\nnameserver 8.8.4.4\nsearch lan\noptions edns0 trust-ad\n"
    );
    let got = resolv_conf_file(b"nameserver ::1\n", DnsOverrides::default(), true).unwrap();
    assert_eq!(
        text(got),
        "nameserver 8.8.8.8\nnameserver 8.8.4.4\nnameserver 2001:4860:4860::8888\nnameserver 2001:4860:4860::8844\n"
    );
}

#[test]
fn resolv_conf_keeps_real_servers_and_takes_overrides() {
    let host = b"nameserver 192.168.1.1 ; router\nnameserver 127.0.0.1\nnameserver fe80::1%eth0\nnameserver 2606:4700:4700::1111\nsearch a.test b.test\nsearch home\n";
    let got = resolv_conf_file(host, DnsOverrides::default(), false).unwrap();
    assert_eq!(text(got), "nameserver 192.168.1.1\nsearch home\n");
    let got = resolv_conf_file(host, DnsOverrides::default(), true).unwrap();
    assert_eq!(
        text(got),
        "nameserver 192.168.1.1\nnameserver fe80::1%eth0\nnameserver 2606:4700:4700::1111\nsearch home\n"
    );
    let dns = DnsOverrides {
        servers: &strings(&["127.0.0.11"]),
        search: &strings(&["."]),
        options: &strings(&["ndots:0"]),
    };
    assert_eq!(
        text(resolv_conf_file(host, dns, false).unwrap()),
        "nameserver 127.0.0.11\noptions ndots:0\n"
    );
    let dns = DnsOverrides {
        servers: &strings(&["dns.google"]),
        ..DnsOverrides::default()
    };
    assert_eq!(
        resolv_conf_file(host, dns, false).unwrap_err().to_string(),
        "IP address is not correctly formatted: dns.google"
    );
    assert_eq!(
        parse_resolv_conf(b"\xff\nnameserver\nnameserver 1.1.1.1 extra\n").nameservers,
        ["1.1.1.1"]
    );
}
