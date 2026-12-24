// SPDX-License-Identifier: Apache-2.0
//! TCP: each connection of the console ends here, in a smoltcp socket that has the far side's
//! address, and its bytes go on over a connection of the host.
//!
//! The console's request is held until the host's connection is open and then accepted, or reset if
//! it failed. From there on each side's end is passed on alone: a side that has finished writing can still
//! read.

use super::{Host, ROUTER, ROUTER_MAC, Stream, is_let_out};
use smoltcp::iface::{Config, Interface, SocketHandle, SocketSet};
use smoltcp::phy::{self, Device, DeviceCapabilities, Medium};
use smoltcp::socket::tcp::{Socket, SocketBuffer, State};
use smoltcp::time::{Duration as WireDuration, Instant};
use smoltcp::wire::{EthernetAddress, HardwareAddress, IpAddress, IpCidr};
use std::io;
use std::net::SocketAddrV4;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

/// The most connections at once; one more is reset.
const MAX_CONNECTIONS: usize = 64;
/// The bytes held for each direction of a connection.
const BUFFER: usize = 32 * 1024;
/// The most frames sent to the console for one video frame: about half of what the access point
/// holds, and far above what the wireless link carries in that time.
const MAX_ARRIVING: usize = 32;
/// The largest Ethernet frame, header included.
const MAX_FRAME: usize = 1514;
/// How often a quiet connection asks whether the console is still there, and how long it waits for
/// any answer. A console that left without a word would hold its connections open otherwise.
const KEEP_ALIVE: WireDuration = WireDuration::from_secs(30);
const TIMEOUT: WireDuration = WireDuration::from_secs(120);
/// How long a closed connection may take to send its reset. One to a console that left never goes
/// out: nobody answers for its hardware address any more.
const LAST_WORD: Duration = Duration::from_secs(1);

/// The wire between smoltcp and the console: one frame in, and the frames out.
#[derive(Default)]
struct Wire {
    from_console: Option<Vec<u8>>,
    to_console: Vec<Vec<u8>>,
}

struct RxToken(Vec<u8>);
struct TxToken<'a>(&'a mut Vec<Vec<u8>>);

impl phy::RxToken for RxToken {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, read: F) -> R {
        read(&self.0)
    }
}

impl phy::TxToken for TxToken<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, length: usize, write: F) -> R {
        let mut frame = vec![0; length];
        let result = write(&mut frame);
        self.0.push(frame);
        result
    }
}

impl Device for Wire {
    type RxToken<'a> = RxToken;
    type TxToken<'a> = TxToken<'a>;

    fn receive(&mut self, _: Instant) -> Option<(RxToken, TxToken<'_>)> {
        let frame = self.from_console.take()?;
        Some((RxToken(frame), TxToken(&mut self.to_console)))
    }

    fn transmit(&mut self, _: Instant) -> Option<TxToken<'_>> {
        (self.to_console.len() < MAX_ARRIVING).then_some(TxToken(&mut self.to_console))
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut capabilities = DeviceCapabilities::default();
        capabilities.medium = Medium::Ethernet;
        capabilities.max_transmission_unit = MAX_FRAME;
        capabilities
    }
}

/// The host's side of a connection.
enum Far<S> {
    Opening(Receiver<io::Result<S>>),
    Open {
        stream: S,
        /// The console's end was passed on.
        finished: bool,
    },
    /// It failed or was never opened; the console's side is reset.
    Lost,
}

struct Connection<S> {
    socket: SocketHandle,
    from: SocketAddrV4,
    to: SocketAddrV4,
    far: Far<S>,
    /// When its socket was first seen closed.
    closed: Option<Duration>,
}

/// The console's connections.
pub struct Tcp<S> {
    wire: Wire,
    interface: Interface,
    sockets: SocketSet<'static>,
    connections: Vec<Connection<S>>,
}

fn instant(now: Duration) -> Instant {
    Instant::from_micros(i64::try_from(now.as_micros()).unwrap_or(i64::MAX))
}

impl<S: Stream> Tcp<S> {
    pub fn new() -> Self {
        let mut wire = Wire::default();
        // The sequence numbers' seed stays 0: the only one on this wire is the console.
        let config = Config::new(HardwareAddress::Ethernet(EthernetAddress(ROUTER_MAC)));
        let mut interface = Interface::new(config, &mut wire, Instant::ZERO);
        interface.update_ip_addrs(|addresses| {
            // The list is empty, so there is room.
            let _ = addresses.push(IpCidr::new(IpAddress::Ipv4(ROUTER), 24));
        });
        // Take what is for any address, not only the router's: smoltcp asks for a route to itself.
        interface.set_any_ip(true);
        // The table is empty, so there is room.
        let _ = interface.routes_mut().add_default_ipv4_route(ROUTER);
        Self {
            wire,
            interface,
            sockets: SocketSet::new(Vec::new()),
            connections: Vec::new(),
        }
    }

    /// How many connections are open or opening.
    pub fn open(&self) -> usize {
        self.connections.len()
    }

    /// Gives smoltcp a frame.
    pub fn pass(&mut self, frame: &[u8], now: Duration) {
        self.wire.from_console = Some(frame.to_vec());
        self.interface
            .poll(instant(now), &mut self.wire, &mut self.sockets);
    }

    /// Takes a segment of the console. One that `opens` a connection to an address that is let out gets a
    /// socket and begins the host's; smoltcp resets one that has no socket.
    pub fn take<H: Host<Stream = S>>(
        &mut self,
        host: &mut H,
        frame: &[u8],
        from: SocketAddrV4,
        to: SocketAddrV4,
        opens: bool,
        now: Duration,
    ) {
        self.forget_refused();
        let known = |connection: &Connection<S>| (connection.from, connection.to) == (from, to);
        let new = opens
            && is_let_out(*to.ip())
            && !host.is_own(*to.ip())
            && self.connections.len() < MAX_CONNECTIONS
            && !self.connections.iter().any(known);
        let socket = new.then(|| self.listen(to)).flatten();
        self.pass(frame, now);
        let Some(socket) = socket else {
            return;
        };
        // The segment was broken if it did not reach the socket.
        if self.sockets.get::<Socket>(socket).state() == State::SynReceived {
            self.connections.push(Connection {
                socket,
                from,
                to,
                far: Far::Opening(host.connect(to)),
                closed: None,
            });
        } else {
            self.sockets.remove(socket);
        }
    }

    /// Drops the connections the console reset before they were open: smoltcp has their sockets listen
    /// again instead of closing them. One that stayed would hold the host's connection, and would take
    /// the console's next request to the same address for itself.
    fn forget_refused(&mut self) {
        self.connections.retain(|connection| {
            let socket = self.sockets.get::<Socket>(connection.socket);
            let listens = socket.state() == State::Listen;
            if listens {
                self.sockets.remove(connection.socket);
            }
            !listens
        });
    }

    /// A socket that waits for the console's request to `to` and holds its answer back.
    fn listen(&mut self, to: SocketAddrV4) -> Option<SocketHandle> {
        let buffer = || SocketBuffer::new(vec![0; BUFFER]);
        let mut socket = Socket::new(buffer(), buffer());
        socket.set_keep_alive(Some(KEEP_ALIVE));
        socket.set_timeout(Some(TIMEOUT));
        // The bytes come from a connection that has already gathered them.
        socket.set_nagle_enabled(false);
        socket.pause_synack(true);
        // Port 0 is no port to listen on.
        socket.listen((IpAddress::Ipv4(*to.ip()), to.port())).ok()?;
        Some(self.sockets.add(socket))
    }

    /// Moves the bytes of every connection, and adds the frames for the console to `arriving`.
    pub fn poll(&mut self, now: Duration, arriving: &mut Vec<Vec<u8>>) {
        self.forget_refused();
        for connection in &mut self.connections {
            let socket = self.sockets.get_mut::<Socket>(connection.socket);
            advance(&mut connection.far, socket);
        }
        self.interface
            .poll(instant(now), &mut self.wire, &mut self.sockets);
        self.connections.retain_mut(|connection| {
            let socket = self.sockets.get::<Socket>(connection.socket);
            if socket.state() != State::Closed {
                return true;
            }
            // One that still has a far side has a reset to send.
            let since = *connection.closed.get_or_insert(now);
            let waits = socket.remote_endpoint().is_some() && now - since < LAST_WORD;
            if !waits {
                self.sockets.remove(connection.socket);
            }
            waits
        });
        arriving.append(&mut self.wire.to_console);
    }
}

/// Brings one connection forward: opens it, or moves its bytes both ways.
fn advance<S: Stream>(far: &mut Far<S>, socket: &mut Socket<'_>) {
    if let Far::Opening(result) = far {
        *far = match result.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(Ok(stream)) => Far::Open {
                stream,
                finished: false,
            },
            Ok(Err(_)) | Err(TryRecvError::Disconnected) => Far::Lost,
        };
        socket.pause_synack(false);
    }
    let moved = match far {
        Far::Open { stream, finished } => exchange(stream, finished, socket),
        // Reported when it failed; the reset below is all that is left.
        Far::Opening(_) | Far::Lost => Err(io::ErrorKind::NotConnected.into()),
    };
    if moved.is_err() {
        socket.abort();
        *far = Far::Lost;
    }
}

/// Moves the bytes that can be moved now. An error is the end of the host's connection.
fn exchange<S: Stream>(
    stream: &mut S,
    finished: &mut bool,
    socket: &mut Socket<'_>,
) -> io::Result<()> {
    while socket.can_recv() {
        let written = socket
            .recv(|bytes| match ready(stream.write(bytes)) {
                Ok(count) => (count.unwrap_or(0), Ok(count)),
                Err(error) => (0, Err(error)),
            })
            .map_err(io::Error::other)??;
        if written.unwrap_or(0) == 0 {
            break;
        }
    }
    let ended = matches!(
        socket.state(),
        State::CloseWait | State::LastAck | State::Closing | State::TimeWait
    );
    if ended && !*finished && !socket.can_recv() {
        // A far side that has gone already fails here; reading says so if it was not in order.
        let _ = stream.finish();
        *finished = true;
    }
    while socket.can_send() {
        let read = socket
            .send(|room| match ready(stream.read(room)) {
                Ok(count) => (count.unwrap_or(0), Ok(count)),
                Err(error) => (0, Err(error)),
            })
            .map_err(io::Error::other)??;
        match read {
            None => break,
            Some(0) => {
                socket.close();
                break;
            }
            Some(_) => {}
        }
    }
    Ok(())
}

/// A call that never waits: `None` when it would have.
fn ready(result: io::Result<usize>) -> io::Result<Option<usize>> {
    match result {
        Ok(count) => Ok(Some(count)),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}
