// SPDX-License-Identifier: Apache-2.0
//! TCP between a console made of smoltcp and the far side of a scripted connection.

use super::*;
use smoltcp::iface::{Config, Interface, SocketHandle, SocketSet};
use smoltcp::phy::{Device, DeviceCapabilities, Loopback, Medium};
use smoltcp::phy::{RxToken as _, TxToken as _};
use smoltcp::socket::tcp::{Socket, SocketBuffer, State};
use smoltcp::time::Instant;
use smoltcp::wire::{EthernetAddress, HardwareAddress, IpAddress, IpCidr};

/// The console's network interface and the router it is on.
struct Console {
    nat: Nat<Shared<World>>,
    world: Shared<World>,
    /// Frames on their way to the console, and frames it sends.
    inbound: Loopback,
    outbound: Loopback,
    interface: Interface,
    sockets: SocketSet<'static>,
    frames: i64,
}

/// A device that reads from one queue and writes to another.
struct Between<'a>(&'a mut Loopback, &'a mut Loopback);

impl Device for Between<'_> {
    type RxToken<'a>
        = <Loopback as Device>::RxToken<'a>
    where
        Self: 'a;
    type TxToken<'a>
        = <Loopback as Device>::TxToken<'a>
    where
        Self: 'a;

    fn receive(&mut self, now: Instant) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
        let (frame, _) = self.0.receive(now)?;
        Some((frame, self.1.transmit(now)?))
    }

    fn transmit(&mut self, now: Instant) -> Option<Self::TxToken<'_>> {
        self.1.transmit(now)
    }

    fn capabilities(&self) -> DeviceCapabilities {
        // Not the loopback's own, which leave the checksums out.
        let mut capabilities = DeviceCapabilities::default();
        capabilities.max_transmission_unit = 1514;
        capabilities
    }
}

impl Console {
    fn new() -> Self {
        let (nat, world) = router(None);
        let mut inbound = Loopback::new(Medium::Ethernet);
        let mut outbound = Loopback::new(Medium::Ethernet);
        let mut device = Between(&mut inbound, &mut outbound);
        let config = Config::new(HardwareAddress::Ethernet(EthernetAddress(MAC)));
        let mut interface = Interface::new(config, &mut device, Instant::ZERO);
        interface.update_ip_addrs(|list| {
            list.push(IpCidr::new(IpAddress::Ipv4(CONSOLE), 24))
                .expect("the list is empty");
        });
        interface
            .routes_mut()
            .add_default_ipv4_route(ROUTER)
            .expect("the table is empty");
        Self {
            nat,
            world,
            inbound,
            outbound,
            interface,
            sockets: SocketSet::new(Vec::new()),
            frames: 0,
        }
    }

    /// Begins to connect to `to` from `port`.
    fn dial(&mut self, port: u16, to: SocketAddrV4) -> SocketHandle {
        let buffer = || SocketBuffer::new(vec![0; 8192]);
        let mut socket = Socket::new(buffer(), buffer());
        let far = (IpAddress::Ipv4(*to.ip()), to.port());
        socket
            .connect(self.interface.context(), far, port)
            .expect("the socket is new");
        self.sockets.add(socket)
    }

    fn poll(&mut self) {
        let now = Instant::from_millis(self.frames * 17);
        let mut device = Between(&mut self.inbound, &mut self.outbound);
        self.interface.poll(now, &mut device, &mut self.sockets);
    }

    /// Runs `frames` video frames.
    fn run(&mut self, frames: u32) {
        for _ in 0..frames {
            self.frames += 1;
            self.poll();
            let now = Instant::from_millis(self.frames * 17);
            let mut sent = Vec::new();
            while let Some((frame, _)) = self.outbound.receive(now) {
                sent.push(frame.consume(<[u8]>::to_vec));
            }
            for frame in self.nat.exchange(&sent) {
                let token = self.inbound.transmit(now).expect("a loopback has room");
                token.consume(frame.len(), |room| room.copy_from_slice(&frame));
            }
            self.poll();
        }
    }

    fn socket(&mut self, handle: SocketHandle) -> &mut Socket<'static> {
        self.sockets.get_mut(handle)
    }

    /// Writes all of `data` and reads until `expected` bytes came, a part in each video frame.
    fn transfer(&mut self, handle: SocketHandle, data: &[u8], expected: usize) -> Vec<u8> {
        let (mut left, mut read) = (data, Vec::new());
        for _ in 0..2000 {
            let socket = self.socket(handle);
            if socket.can_send() {
                left = &left[socket.send_slice(left).expect("it can send")..];
            }
            while socket.can_recv() {
                socket
                    .recv(|bytes| {
                        read.extend_from_slice(bytes);
                        (bytes.len(), ())
                    })
                    .expect("it can receive");
            }
            if left.is_empty() && socket.send_queue() == 0 && read.len() >= expected {
                break;
            }
            self.run(1);
        }
        read
    }

    /// Opens the oldest waiting connection of the host.
    fn accept(&mut self) -> Shared<Pipe> {
        let pipe = Shared::<Pipe>::default();
        pipe.get().room = usize::MAX;
        let (_, sender) = self.world.get().connecting.remove(0);
        sender
            .send(Ok(pipe.clone()))
            .unwrap_or_else(|_| panic!("the router waits"));
        self.run(3);
        pipe
    }
}

/// A console with a connection to [`FAR`] that is open on both sides.
fn connected() -> (Console, SocketHandle, Shared<Pipe>) {
    let mut console = Console::new();
    let handle = console.dial(4000, FAR);
    console.run(5);
    let pipe = console.accept();
    assert_eq!(console.socket(handle).state(), State::Established);
    (console, handle, pipe)
}

/// What is open once `frames` video frames went by without a word from the console.
fn open_after(console: &mut Console, frames: u32) -> (usize, usize) {
    (0..frames).for_each(|_| drop(console.nat.exchange(&[])));
    console.nat.open()
}

/// `length` bytes that repeat only after a long time.
fn bytes(length: u32) -> Vec<u8> {
    (0..length)
        .map(|n| (n.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect()
}

#[test]
fn given_a_host_still_connecting_when_the_console_dials_then_it_waits_for_the_host() {
    let mut console = Console::new();
    let handle = console.dial(4000, FAR);
    console.run(5);
    let asked: Vec<_> = console.world.get().connecting.iter().map(|c| c.0).collect();
    assert_eq!(asked, [FAR]);
    assert_eq!(console.socket(handle).state(), State::SynSent);
    console.accept();
    assert_eq!(console.socket(handle).state(), State::Established);
    assert_eq!(console.nat.open(), (1, 0));
}

#[test]
fn given_a_far_side_that_refuses_when_the_console_dials_then_its_connection_is_reset() {
    let mut console = Console::new();
    let handle = console.dial(4000, FAR);
    console.run(5);
    let (_, sender) = console.world.get().connecting.remove(0);
    let refused = sender.send(Err(io::ErrorKind::ConnectionRefused.into()));
    assert!(refused.is_ok());
    console.run(3);
    assert_eq!(console.socket(handle).state(), State::Closed);
    assert_eq!(console.nat.open(), (0, 0));
}

#[test]
fn given_a_host_that_loses_the_attempt_when_the_console_dials_then_its_connection_is_reset() {
    let mut console = Console::new();
    let handle = console.dial(4000, FAR);
    console.run(5);
    console.world.get().connecting.clear();
    console.run(3);
    assert_eq!(console.socket(handle).state(), State::Closed);
}

#[test]
fn given_addresses_that_are_not_let_out_when_the_console_dials_them_then_they_are_reset_and_not_tried()
 {
    let mut console = Console::new();
    let handle = console.dial(4000, SocketAddrV4::new(Ipv4Addr::LOCALHOST, 80));
    let router = console.dial(4001, SocketAddrV4::new(ROUTER, 53));
    let link = console.dial(4002, SocketAddrV4::new(Ipv4Addr::new(169, 254, 0, 1), 80));
    console.run(5);
    assert_eq!(console.world.get().connecting.len(), 0);
    let states = [handle, router, link].map(|handle| console.socket(handle).state());
    assert_eq!(states, [State::Closed; 3]);
}

#[test]
fn given_a_connection_when_much_is_moved_both_ways_then_every_byte_arrives_in_order() {
    let (mut console, handle, pipe) = connected();
    let (up, down) = (bytes(150_000), bytes(200_000));
    pipe.get().unread.extend(&down);
    let read = console.transfer(handle, &up, down.len());
    console.run(2);
    assert!(read == down, "read {} of {}", read.len(), down.len());
    assert!(pipe.get().written == up);
}

#[test]
fn given_a_far_side_that_is_full_when_the_console_writes_then_the_bytes_wait() {
    let (mut console, handle, pipe) = connected();
    pipe.get().room = 3;
    console.transfer(handle, b"ping", 0);
    console.run(3);
    assert_eq!(pipe.get().written, b"pin");
    pipe.get().room = 10;
    console.run(1);
    assert_eq!(pipe.get().written, b"ping");
}

#[test]
fn given_a_far_side_that_ends_when_the_console_still_writes_then_it_is_passed_on() {
    let (mut console, handle, pipe) = connected();
    pipe.get().unread.extend(b"last");
    pipe.get().ended = true;
    assert_eq!(console.transfer(handle, b"", 4), b"last");
    console.run(3);
    assert_eq!(console.socket(handle).state(), State::CloseWait);
    console.transfer(handle, b"more", 0);
    console.run(3);
    assert_eq!(pipe.get().written, b"more");
}

#[test]
fn given_a_console_that_ends_when_the_far_side_still_writes_then_it_arrives() {
    let (mut console, handle, pipe) = connected();
    console.transfer(handle, b"last", 0);
    console.socket(handle).close();
    console.run(3);
    assert_eq!(pipe.get().written, b"last");
    assert!(pipe.get().finished);
    pipe.get().unread.extend(b"more");
    assert_eq!(console.transfer(handle, b"", 4), b"more");
}

#[test]
fn given_both_sides_ended_when_the_last_word_is_said_then_the_connection_is_forgotten() {
    let (mut console, handle, pipe) = connected();
    console.socket(handle).close();
    console.run(3);
    pipe.get().ended = true;
    console.run(5);
    assert_eq!(console.nat.open(), (0, 0));
}

#[test]
fn given_a_connection_when_the_far_side_breaks_then_the_console_is_reset() {
    let (mut console, handle, pipe) = connected();
    pipe.get().broken = true;
    console.run(3);
    assert_eq!(console.socket(handle).state(), State::Closed);
    assert_eq!(console.nat.open(), (0, 0));
}

#[test]
fn given_a_connection_when_the_console_resets_it_then_the_host_drops_it() {
    let (mut console, handle, pipe) = connected();
    console.socket(handle).abort();
    console.run(3);
    assert_eq!(console.nat.open(), (0, 0));
    // The test holds the only end that is left.
    assert_eq!(Arc::strong_count(&pipe.0), 1);
}

#[test]
fn given_a_console_that_left_when_two_minutes_pass_then_its_connection_is_dropped() {
    let (mut console, handle, _) = connected();
    console.sockets.remove(handle);
    assert_eq!(open_after(&mut console, 6000), (1, 0));
    assert_eq!(open_after(&mut console, 4000), (0, 0));
}

#[test]
fn given_a_quiet_connection_when_minutes_pass_then_it_stays_open() {
    let (mut console, handle, _) = connected();
    console.run(15_000);
    assert_eq!(console.socket(handle).state(), State::Established);
}

#[test]
fn given_every_connection_in_use_when_one_more_is_dialed_then_it_is_reset() {
    let mut console = Console::new();
    let handles: Vec<_> = (0..65).map(|n| console.dial(4000 + n, FAR)).collect();
    console.run(10);
    let states: Vec<_> = handles
        .iter()
        .map(|&handle| console.socket(handle).state())
        .collect();
    assert_eq!(states.iter().filter(|s| **s == State::Closed).count(), 1);
    assert_eq!(console.nat.open(), (64, 0));
}

#[test]
fn given_the_hosts_own_address_when_the_console_dials_it_then_it_is_reset() {
    let mut console = Console::new();
    console.world.get().own = Some(*HOME.ip());
    let handle = console.dial(4000, HOME);
    console.run(5);
    assert_eq!(console.world.get().connecting.len(), 0);
    assert_eq!(console.socket(handle).state(), State::Closed);
}

#[test]
fn given_a_console_that_gave_up_when_the_host_connects_after_all_then_nothing_is_left_of_it() {
    let mut console = Console::new();
    let handle = console.dial(4000, FAR);
    console.run(5);
    // Without a word: the console answers the late acceptance with a reset.
    console.sockets.remove(handle);
    let pipe = console.accept();
    console.run(3);
    assert_eq!(console.nat.open(), (0, 0));
    assert_eq!(Arc::strong_count(&pipe.0), 1);
}

#[test]
fn given_a_reset_while_the_host_connects_when_the_console_dials_again_then_it_gets_the_new_one() {
    let mut console = Console::new();
    let given_up = console.dial(4000, FAR);
    console.run(5);
    console.socket(given_up).abort();
    let handle = console.dial(4001, FAR);
    console.run(5);
    assert_eq!(console.nat.open(), (1, 0));
    // The first attempt was dropped, so the one that is left is the second's.
    console.world.get().connecting.remove(0);
    let pipe = console.accept();
    pipe.get().unread.extend(b"new");
    assert_eq!(console.transfer(handle, b"", 3), b"new");
}

#[test]
fn given_a_server_at_home_when_the_console_dials_it_then_it_answers() {
    let mut console = Console::new();
    let handle = console.dial(4000, HOME);
    console.run(5);
    let pipe = console.accept();
    pipe.get().unread.extend(b"home");
    assert_eq!(console.transfer(handle, b"", 3), b"home");
}
