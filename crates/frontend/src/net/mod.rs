// SPDX-License-Identifier: Apache-2.0
//! The network behind the virtual access point (`docs/hw/access-point.md`): a small router with
//! address translation, from the console's Ethernet frames to ordinary sockets of the host.
//!
//! The core hands out the frames a program sent and takes the ones that arrive; everything from
//! there on is this module's. It needs no privilege and no network device of the host:
//!
//! - **the local network** is made up. The console is 10.0.0.2, the router 10.0.0.1. The router
//!   answers ARP for itself, gives the address out by DHCP ([`dhcp`]) and is the name server
//!   ([`dns`]);
//! - **UDP** ([`udp`]): one host socket for each port of the console;
//! - **TCP** ([`tcp`]): the console's connection ends here, in smoltcp, and a host connection
//!   carries its bytes on. A connection is accepted only once the host's is open, so a program sees
//!   a refused connection as refused.
//!
//! The host's side is the [`Host`] trait: [`os::OsHost`] has the sockets, a test has a script.
//!
//! # What is let out
//!
//! A program reaches the Internet and the network the host is in, so that a server at home works
//! ([`is_let_out`]; decided in #386). It does not reach the host itself ([`Host::is_own`]), whose
//! services often trust whoever is on the same machine. Nothing from outside reaches the console
//! unless the console wrote to it first.
//!
//! # Time
//!
//! Time here is the console's: it advances by a frame at each [`Nat::exchange`]. A run that is
//! paused therefore loses no connection to a timeout on this side.
//!
//! Not handled: IP fragments, ICMP (a ping has no answer) and IPv6.

mod dhcp;
mod dns;
pub mod os;
pub mod settings;
mod tcp;
mod udp;
mod wire;

use crate::pacing::FRAME_TIME;
use ninge_core::Station;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::mpsc::Receiver;
use std::time::Duration;
use wire::Sent;

/// The router: the console's gateway, DHCP server and name server.
pub const ROUTER: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 1);
/// The address the console is given.
pub const CONSOLE: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 2);
/// The router's hardware address: locally administered, and not the access point's own.
const ROUTER_MAC: [u8; 6] = [0x02, 0, 0, 0, 0, 0xFF];
/// The local network's mask: 10.0.0.0/24.
const MASK: Ipv4Addr = Ipv4Addr::new(255, 255, 255, 0);
/// The port of a name server.
const DNS_PORT: u16 = 53;

/// A connection of the host. Reading and writing never wait: they fail with
/// [`io::ErrorKind::WouldBlock`].
pub trait Stream: Read + Write {
    /// Says that nothing more will be written; reading goes on.
    fn finish(&mut self) -> io::Result<()>;
}

/// A socket of the host for datagrams. Neither call waits.
pub trait Datagrams {
    /// Sends `data` to `to`.
    fn send(&mut self, data: &[u8], to: SocketAddrV4) -> io::Result<()>;
    /// Takes one datagram that arrived: its length in `buffer` and who sent it.
    fn receive(&mut self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddrV4)>;
}

/// What the router needs from the host. What can take long answers over a channel; one that closes
/// without an answer is a failure.
pub trait Host {
    /// A connection.
    type Stream: Stream;
    /// A socket for datagrams.
    type Datagrams: Datagrams;

    /// Begins to connect to `to`.
    fn connect(&mut self, to: SocketAddrV4) -> Receiver<io::Result<Self::Stream>>;
    /// Opens a socket for datagrams on a port of the host's choice.
    fn datagrams(&mut self) -> io::Result<Self::Datagrams>;
    /// Whether `address` is the host's own, be it a private or a public one.
    fn is_own(&mut self, address: Ipv4Addr) -> bool;
    /// Begins to look up the IPv4 addresses of `name`.
    fn look_up(&mut self, name: &str) -> Receiver<io::Result<Vec<Ipv4Addr>>>;
}

/// The other side of the access point, as the app sees it.
pub trait Network {
    /// Takes the Ethernet frames the program sent in the last video frame, and returns the ones that
    /// arrive before the next.
    fn exchange(&mut self, sent: &[Vec<u8>]) -> Vec<Vec<u8>>;

    /// How many TCP connections and UDP ports are open, for the panel.
    fn open(&self) -> (usize, usize);
}

/// The network of a run: what is behind the access point, and the file of the machine's settings.
pub struct Online {
    /// The other side.
    pub network: Box<dyn Network + Send>,
    /// Where the settings a program writes are kept; `None` keeps none.
    pub settings: Option<settings::SettingsFile>,
}

/// What the panel says about the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    /// How far the program has joined the access point.
    pub station: Station,
    /// Open TCP connections and UDP ports together.
    pub open: usize,
}

/// Whether `address` is one of the Internet or of a private network: not loopback, not link-local,
/// not a carrier's, not a group, not reserved, and not in the console's own made-up network, where
/// only the router is.
pub fn is_let_out(address: Ipv4Addr) -> bool {
    let [first, second, ..] = address.octets();
    let carrier = first == 100 && (64..128).contains(&second);
    !(first == 0
        || first >= 224
        || carrier
        || address & MASK == ROUTER & MASK
        || address.is_loopback()
        || address.is_link_local())
}

/// The router. See the module.
pub struct Nat<H: Host> {
    host: H,
    /// The name server to pass queries to; without one the host's own resolver answers.
    name_server: Option<SocketAddrV4>,
    names: dns::Lookups,
    udp: udp::Udp<H::Datagrams>,
    tcp: tcp::Tcp<H::Stream>,
    /// Exchanges so far, which is the time.
    frames: u32,
}

impl<H: Host> Nat<H> {
    /// A router on `host`. It passes name queries to `name_server`, or asks the host's own
    /// resolver when there is none.
    pub fn new(host: H, name_server: Option<Ipv4Addr>) -> Self {
        Self {
            host,
            name_server: name_server.map(|address| SocketAddrV4::new(address, DNS_PORT)),
            names: dns::Lookups::default(),
            udp: udp::Udp::default(),
            tcp: tcp::Tcp::new(),
            frames: 0,
        }
    }

    /// Handles one frame of the console, and adds what is answered at once to `arriving`.
    fn take(&mut self, frame: &[u8], now: Duration, arriving: &mut Vec<Vec<u8>>) {
        match wire::read(frame) {
            Some(Sent::Router) => self.tcp.pass(frame, now),
            Some(Sent::Tcp { from, to, opens }) if *from.ip() == CONSOLE => {
                self.tcp.take(&mut self.host, frame, from, to, opens, now);
            }
            Some(Sent::Udp {
                mac,
                from,
                to,
                data,
            }) => self.datagram(mac, from, to, data, arriving),
            _ => {}
        }
    }

    fn datagram(
        &mut self,
        mac: [u8; 6],
        from: SocketAddrV4,
        to: SocketAddrV4,
        data: &[u8],
        arriving: &mut Vec<Vec<u8>>,
    ) {
        if to.port() == dhcp::SERVER_PORT && matches!(*to.ip(), ROUTER | Ipv4Addr::BROADCAST) {
            arriving.extend(dhcp::answer(mac, data));
        } else if *from.ip() != CONSOLE {
            // Not from the address the console was given: there is no way to answer it.
        } else if to == SocketAddrV4::new(ROUTER, DNS_PORT) {
            match self.name_server {
                Some(server) => self
                    .udp
                    .send(&mut self.host, mac, from.port(), (to, server), data),
                None => arriving.extend(self.names.ask(&mut self.host, mac, from, data)),
            }
        } else if is_let_out(*to.ip()) && !self.host.is_own(*to.ip()) {
            self.udp
                .send(&mut self.host, mac, from.port(), (to, to), data);
        }
    }
}

impl<H: Host> Network for Nat<H> {
    fn exchange(&mut self, sent: &[Vec<u8>]) -> Vec<Vec<u8>> {
        self.frames = self.frames.saturating_add(1);
        let now = FRAME_TIME * self.frames;
        let mut arriving = Vec::new();
        for frame in sent {
            self.take(frame, now, &mut arriving);
        }
        self.names.poll(&mut arriving);
        self.udp.poll(now, &mut arriving);
        self.tcp.poll(now, &mut arriving);
        arriving
    }

    fn open(&self) -> (usize, usize) {
        (self.tcp.open(), self.udp.open())
    }
}

#[cfg(test)]
mod tests;
