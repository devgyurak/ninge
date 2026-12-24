// SPDX-License-Identifier: Apache-2.0
//! The host's sockets and resolver, behind [`Host`]. Kept thin: what is decided is decided in the
//! modules that are tested. Connecting and looking up wait, so each has a thread of its own that
//! ends with its answer.

use super::{Datagrams, Host, Stream};
use std::io;
use std::net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

/// How long a connection may take to open.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// The most connections and lookups that wait at once. A program that gives up on one frees its
/// place in the router long before the thread here ends.
const MAX_WAITING: usize = 96;

/// The operating system's network.
#[derive(Debug, Default)]
pub struct OsHost {
    /// How many threads are waiting: each holds a clone.
    waiting: Arc<()>,
}

impl OsHost {
    /// Runs `work` on a thread of its own and hands its result over. One that cannot be started
    /// closes the channel, which the caller takes as a failure.
    fn on_thread<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Receiver<T> {
        let (sender, receiver) = channel();
        if Arc::strong_count(&self.waiting) <= MAX_WAITING {
            let waiting = Arc::clone(&self.waiting);
            let _ = thread::Builder::new()
                .name("ninge-net".to_string())
                .spawn(move || {
                    // The caller may have given up on the answer.
                    let _ = sender.send(work());
                    drop(waiting);
                });
        }
        receiver
    }
}

impl Host for OsHost {
    type Stream = TcpStream;
    type Datagrams = UdpSocket;

    fn connect(&mut self, to: SocketAddrV4) -> Receiver<io::Result<TcpStream>> {
        self.on_thread(move || {
            let stream = TcpStream::connect_timeout(&SocketAddr::V4(to), CONNECT_TIMEOUT)?;
            stream.set_nonblocking(true)?;
            stream.set_nodelay(true)?;
            Ok(stream)
        })
    }

    fn datagrams(&mut self) -> io::Result<UdpSocket> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        socket.set_nonblocking(true)?;
        Ok(socket)
    }

    fn is_own(&mut self, address: Ipv4Addr) -> bool {
        // Connecting a datagram socket sends nothing: the system only picks the address it would
        // send from, which is the same one for the host itself.
        UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
            .and_then(|socket| {
                socket.connect((address, 9))?;
                socket.local_addr()
            })
            .is_ok_and(|from| from.ip() == address)
    }

    fn look_up(&mut self, name: &str) -> Receiver<io::Result<Vec<Ipv4Addr>>> {
        // The dot at the end: the name is complete, and the host's search domains are not tried.
        let name = format!("{name}.");
        self.on_thread(move || {
            let found = (name.as_str(), 0).to_socket_addrs()?;
            Ok(found
                .filter_map(|address| match address {
                    SocketAddr::V4(address) => Some(*address.ip()),
                    SocketAddr::V6(_) => None,
                })
                .collect())
        })
    }
}

impl Stream for TcpStream {
    fn finish(&mut self) -> io::Result<()> {
        self.shutdown(Shutdown::Write)
    }
}

impl Datagrams for UdpSocket {
    fn send(&mut self, data: &[u8], to: SocketAddrV4) -> io::Result<()> {
        self.send_to(data, to).map(drop)
    }

    fn receive(&mut self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddrV4)> {
        match self.recv_from(buffer)? {
            (length, SocketAddr::V4(from)) => Ok((length, from)),
            // The socket is bound to an IPv4 address.
            (_, SocketAddr::V6(_)) => Err(io::ErrorKind::InvalidData.into()),
        }
    }
}
