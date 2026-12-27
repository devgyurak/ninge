// SPDX-License-Identifier: Apache-2.0
//! The router against a scripted host and a console made of smoltcp. No test opens a socket.

mod connections;
mod datagrams;
mod local;
mod names;

use super::wire::{self, Sent};
use super::{CONSOLE, Datagrams, Host, Nat, Network, ROUTER, ROUTER_MAC, Stream};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};

/// The console's hardware address, and a public address (RFC 5737).
const MAC: [u8; 6] = [0x02, 1, 2, 3, 4, 5];
const FAR: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(203, 0, 113, 7), 7);
/// A server in the network the host is in.
const HOME: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(192, 168, 0, 9), 7);

/// A value the test and the router's host both hold.
#[derive(Default)]
struct Shared<T>(Arc<Mutex<T>>);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> Shared<T> {
    fn get(&self) -> MutexGuard<'_, T> {
        self.0.lock().expect("not poisoned")
    }
}

/// The far side of a connection.
#[derive(Default)]
struct Pipe {
    /// What the console wrote, and how many more bytes fit.
    written: Vec<u8>,
    room: usize,
    finished: bool,
    /// What the console has not read yet, and whether anything follows.
    unread: VecDeque<u8>,
    ended: bool,
    broken: bool,
}

impl Pipe {
    fn check(&self) -> io::Result<()> {
        if self.broken {
            return Err(io::ErrorKind::ConnectionReset.into());
        }
        Ok(())
    }
}

impl Read for Shared<Pipe> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut pipe = self.get();
        pipe.check()?;
        if pipe.unread.is_empty() && !pipe.ended {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        pipe.unread.read(buffer)
    }
}

impl Write for Shared<Pipe> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut pipe = self.get();
        pipe.check()?;
        let count = bytes.len().min(pipe.room);
        if count == 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        pipe.room -= count;
        pipe.written.extend_from_slice(&bytes[..count]);
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Stream for Shared<Pipe> {
    fn finish(&mut self) -> io::Result<()> {
        self.get().finished = true;
        Ok(())
    }
}

/// What the router asked the host for, and what the host has for it.
#[derive(Default)]
struct World {
    connecting: Vec<(SocketAddrV4, Sender<io::Result<Shared<Pipe>>>)>,
    names: Vec<(String, Sender<io::Result<Vec<Ipv4Addr>>>)>,
    /// How many datagram sockets were opened, and whether opening one fails.
    sockets: usize,
    no_sockets: bool,
    /// The host's own address.
    own: Option<Ipv4Addr>,
    sent: Vec<(Vec<u8>, SocketAddrV4)>,
    /// Datagrams for whichever socket asks first.
    arriving: VecDeque<(Vec<u8>, SocketAddrV4)>,
}

impl Host for Shared<World> {
    type Stream = Shared<Pipe>;
    type Datagrams = Shared<World>;

    fn connect(&mut self, to: SocketAddrV4) -> Receiver<io::Result<Shared<Pipe>>> {
        let (sender, receiver) = channel();
        self.get().connecting.push((to, sender));
        receiver
    }

    fn datagrams(&mut self) -> io::Result<Shared<World>> {
        let mut world = self.get();
        if world.no_sockets {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        world.sockets += 1;
        Ok(self.clone())
    }

    fn is_own(&mut self, address: Ipv4Addr) -> bool {
        self.get().own == Some(address)
    }

    fn look_up(&mut self, name: &str) -> Receiver<io::Result<Vec<Ipv4Addr>>> {
        let (sender, receiver) = channel();
        self.get().names.push((name.to_string(), sender));
        receiver
    }
}

impl Datagrams for Shared<World> {
    fn send(&mut self, data: &[u8], to: SocketAddrV4) -> io::Result<()> {
        self.get().sent.push((data.to_vec(), to));
        Ok(())
    }

    fn receive(&mut self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddrV4)> {
        let next = self.get().arriving.pop_front();
        let (data, from) = next.ok_or(io::ErrorKind::WouldBlock)?;
        let length = data.len().min(buffer.len());
        buffer[..length].copy_from_slice(&data[..length]);
        Ok((length, from))
    }
}

/// A router and its host.
fn router(name_server: Option<Ipv4Addr>) -> (Nat<Shared<World>>, Shared<World>) {
    let world = Shared::<World>::default();
    (Nat::new(world.clone(), name_server), world)
}

fn console(port: u16) -> SocketAddrV4 {
    SocketAddrV4::new(CONSOLE, port)
}

/// A datagram as the console sends it.
fn sent(from: SocketAddrV4, to: SocketAddrV4, data: &[u8]) -> Vec<u8> {
    let mut frame = wire::datagram(ROUTER_MAC, from, to, data).expect("the data fits");
    frame[6..12].copy_from_slice(&MAC);
    frame
}

/// A datagram that arrived: from, to, and its data.
type Arrived = (SocketAddrV4, SocketAddrV4, Vec<u8>);

/// The datagrams in `frames`, all of which must be datagrams from the router to the console.
fn arrived(frames: &[Vec<u8>]) -> Vec<Arrived> {
    frames
        .iter()
        .map(|frame| {
            assert_eq!(frame[..6], MAC);
            match wire::read(frame) {
                Some(Sent::Udp {
                    mac,
                    from,
                    to,
                    data,
                }) => {
                    assert_eq!(mac, ROUTER_MAC);
                    (from, to, data.to_vec())
                }
                other => panic!("not a datagram: {other:?}"),
            }
        })
        .collect()
}
