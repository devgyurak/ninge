// SPDX-License-Identifier: Apache-2.0
//! UDP: one host socket for each port of the console, so every peer sees the console at the same
//! address and port. A datagram comes in only from an address the console wrote to.

use super::{CONSOLE, Datagrams, Host, wire};
use std::collections::BTreeMap;
use std::net::SocketAddrV4;
use std::time::Duration;

/// The most ports open at once; a new one takes the place of the one unused for the longest.
const MAX_PORTS: usize = 32;
/// The most peers of one port.
const MAX_PEERS: usize = 64;
/// How long a port stays open without a datagram, either way.
const IDLE: Duration = Duration::from_secs(120);
/// The most datagrams taken from the host for one video frame, far above what the wireless link
/// carries in that time; the rest wait in the host's sockets.
const MAX_ARRIVING: usize = 16;

/// A port of the console.
struct Port<D> {
    socket: D,
    mac: [u8; 6],
    /// Whom the console wrote to: the peer's address, and the one the console knows it by. They
    /// differ for a name server.
    peers: BTreeMap<SocketAddrV4, SocketAddrV4>,
    used: Duration,
}

/// The console's open ports.
pub struct Udp<D> {
    ports: BTreeMap<u16, Port<D>>,
    /// The port that is asked first what arrived, so that a busy one does not keep the others waiting.
    first: u16,
    now: Duration,
}

impl<D> Default for Udp<D> {
    fn default() -> Self {
        Self {
            ports: BTreeMap::new(),
            first: 0,
            now: Duration::ZERO,
        }
    }
}

impl<D: Datagrams> Udp<D> {
    /// How many ports are open.
    pub fn open(&self) -> usize {
        self.ports.len()
    }

    /// Sends `data` from the console's `port`. `to` is the address the console wrote to and the
    /// one it is passed to. A failure is a lost datagram, as anywhere on the way.
    pub fn send<H: Host<Datagrams = D>>(
        &mut self,
        host: &mut H,
        mac: [u8; 6],
        port: u16,
        to: (SocketAddrV4, SocketAddrV4),
        data: &[u8],
    ) {
        let (known_as, peer) = to;
        if !self.ports.contains_key(&port) {
            let Ok(socket) = host.datagrams() else {
                return;
            };
            if self.ports.len() >= MAX_PORTS {
                let oldest = self.ports.iter().min_by_key(|(_, open)| open.used);
                let oldest = oldest.map(|(&port, _)| port);
                oldest.and_then(|port| self.ports.remove(&port));
            }
            self.ports.insert(
                port,
                Port {
                    socket,
                    mac,
                    peers: BTreeMap::new(),
                    used: self.now,
                },
            );
        }
        let Some(open) = self.ports.get_mut(&port) else {
            return;
        };
        if open.peers.len() >= MAX_PEERS && !open.peers.contains_key(&peer) {
            open.peers.pop_first();
        }
        open.peers.insert(peer, known_as);
        open.used = self.now;
        // Lost, as the caller was told.
        let _ = open.socket.send(data, peer);
    }

    /// Adds what arrived to `arriving`, and closes the ports that were idle for too long.
    pub fn poll(&mut self, now: Duration, arriving: &mut Vec<Vec<u8>>) {
        self.now = now;
        let mut left = MAX_ARRIVING;
        // One byte more than fits, so a longer datagram is seen to be too long, not cut.
        let mut buffer = [0; wire::MAX_DATA + 1];
        let (before, from_first) = (
            self.ports.range(..self.first),
            self.ports.range(self.first..),
        );
        let turns: Vec<u16> = from_first.chain(before).map(|(&port, _)| port).collect();
        for port in turns {
            let Some(open) = self.ports.get_mut(&port) else {
                continue;
            };
            while left > 0 {
                let Ok((length, peer)) = open.socket.receive(&mut buffer) else {
                    break;
                };
                left -= 1;
                let Some(&known_as) = open.peers.get(&peer) else {
                    continue;
                };
                open.used = now;
                let to = SocketAddrV4::new(CONSOLE, port);
                arriving.extend(wire::datagram(open.mac, known_as, to, &buffer[..length]));
            }
            if left == 0 {
                self.first = port.wrapping_add(1);
                break;
            }
        }
        self.ports.retain(|_, open| now - open.used < IDLE);
    }
}
