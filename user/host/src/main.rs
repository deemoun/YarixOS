//! host: DNS lookup. `host NAME [SERVER[:PORT]]` prints the aliases followed and the IPv4
//! addresses of NAME, asking the configured DNS servers (or SERVER). Exit status 1 if the
//! name does not resolve.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use core::fmt::Write;

use yarixos_rt::cli::Io;
use yarixos_rt::net::{self, Resolver, SocketAddr};
use yarixos_rt::{Error, process};

yarixos_rt::entry!(main);

fn main() -> i32 {
    let mut io = Io::take();
    let mut iter = process::args().skip(1).peekable();
    let ipv6 = iter.next_if_eq(&"-6").is_some();
    let args: Vec<_> = iter.collect();
    let Some(&name) = args.first().filter(|a| !a.starts_with('-')) else {
        let _ = io
            .err()
            .write_str("usage: host [-6] NAME [SERVER[:PORT]]\n");
        return 2;
    };
    let resolver = match args.get(1) {
        Some(s) => {
            let server = SocketAddr::parse(s)
                .or_else(|| net::IpAddr::parse(s).map(|ip| SocketAddr::new(ip, 53)));
            let Some(server) = server else {
                let _ = writeln!(io.err(), "host: bad server address {s}");
                return 2;
            };
            let _ = writeln!(
                io.out,
                "Using domain server:\nAddress: {}#{}\n",
                server.ip, server.port
            );
            Resolver::with_servers(vec![server])
        }
        None => Resolver::system(),
    };
    if ipv6 {
        report(resolver.lookup6(name), name, "IPv6 address", &mut io)
    } else {
        report(resolver.lookup(name), name, "address", &mut io)
    }
}

fn report<A: core::fmt::Display>(
    lookup: yarixos_rt::Result<net::Lookup<A>>,
    name: &str,
    kind: &str,
    io: &mut Io,
) -> i32 {
    match lookup {
        Ok(l) => {
            let mut owner = name;
            for a in &l.aliases {
                let _ = writeln!(io.out, "{owner} is an alias for {a}.");
                owner = a;
            }
            for a in &l.addrs {
                let _ = writeln!(io.out, "{owner} has {kind} {a}");
            }
            0
        }
        Err(Error::NOT_FOUND) => {
            let _ = writeln!(io.out, "Host {name} not found: 3(NXDOMAIN)");
            1
        }
        Err(e) => {
            let _ = writeln!(io.err(), "host: {name}: {}", net::error_text(e));
            1
        }
    }
}
