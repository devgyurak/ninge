// SPDX-License-Identifier: Apache-2.0
//! The whole way from a program to a host's sockets: the wireless ROM (`testroms/wifi/`) in the app,
//! on the virtual access point, behind the frontend's router (`ninge::net`). The host is a script
//! that knows `echo.test` and echoes what is written to it; no test touches a real network.

use ninge::app::App;
use ninge::layout::TermSize;
use ninge::net::{Datagrams, Host, Nat, Online, Stream};
use ninge::record::Recorder;
use ninge::source::{Source, boot};
use ninge_core::input_log::parse;
use ninge_core::{Machine, Station};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

/// Screen block 31 of engine A's BG window, and the cells in a map row.
const MAP: u32 = 0x0600_F800;
const ROW_CELLS: u32 = 32;
const FRAMES: u32 = 90;
/// A public address (RFC 5737), and the echo service's port.
const FAR: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(203, 0, 113, 7), 7);

/// What was written comes back.
#[derive(Default)]
struct Echo {
    bytes: VecDeque<u8>,
    datagrams: VecDeque<Vec<u8>>,
    finished: bool,
}

impl Read for Echo {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.bytes.is_empty() && !self.finished {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.bytes.read(buffer)
    }
}

impl Write for Echo {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.bytes.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Stream for Echo {
    fn finish(&mut self) -> io::Result<()> {
        self.finished = true;
        Ok(())
    }
}

impl Datagrams for Echo {
    fn send(&mut self, data: &[u8], to: SocketAddrV4) -> io::Result<()> {
        assert_eq!(to, FAR);
        self.datagrams.push_back(data.to_vec());
        Ok(())
    }

    fn receive(&mut self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddrV4)> {
        let data = self
            .datagrams
            .pop_front()
            .ok_or(io::ErrorKind::WouldBlock)?;
        buffer[..data.len()].copy_from_slice(&data);
        Ok((data.len(), FAR))
    }
}

struct EchoHost;

/// A channel that has its answer already.
fn now<T>(value: T) -> Receiver<T> {
    let (sender, receiver) = channel();
    sender.send(value).expect("the receiver is here");
    receiver
}

impl Host for EchoHost {
    type Stream = Echo;
    type Datagrams = Echo;

    fn connect(&mut self, to: SocketAddrV4) -> Receiver<io::Result<Echo>> {
        assert_eq!(to, FAR);
        now(Ok(Echo::default()))
    }

    fn datagrams(&mut self) -> io::Result<Echo> {
        Ok(Echo::default())
    }

    fn is_own(&mut self, _: Ipv4Addr) -> bool {
        false
    }

    fn look_up(&mut self, name: &str) -> Receiver<io::Result<Vec<Ipv4Addr>>> {
        assert_eq!(name, "echo.test");
        now(Ok(vec![*FAR.ip()]))
    }
}

/// The input log as it is written.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("not poisoned").write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn booted() -> Machine {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testroms/build/wifi.nds");
    let rom = std::fs::read(path).expect("wifi ROM is built");
    let mut machine = boot(rom).expect("wifi ROM has a valid header");
    machine.set_access_point(true);
    machine
}

/// Runs the ROM in the app and returns it with the log of the run.
fn run() -> (App, String) {
    let machine = booted();
    let log = Log::default();
    let recorder = Recorder::begin(Box::new(log.clone()), PathBuf::from("run.ninput"), &machine)
        .expect("a buffer can be written");
    let size = TermSize {
        cols: 120,
        rows: 50,
        cell_w: 10,
        cell_h: 20,
        px_known: true,
    };
    let mut app = App::new(size)
        .with_clock(|| 0)
        .with_source(Source::Machine(Box::new(machine)))
        .with_recorder(Some(recorder))
        .with_network(Some(Online {
            network: Box::new(Nat::new(EchoHost, None)),
            settings: None,
        }));
    (0..FRAMES).for_each(|_| app.step());
    let written = log.0.lock().expect("not poisoned").clone();
    (app, String::from_utf8(written).expect("the log is text"))
}

/// The first `count` rows of the console as text.
fn rows(machine: &Machine, count: u32) -> Vec<String> {
    let cell = |row: u32, column: u32| {
        let at = MAP + (row * ROW_CELLS + column) * 2;
        let entry = machine.inspect().arm9_peek16(at);
        char::from_u32(u32::from(entry & 0x3FF) + 32).unwrap_or('?')
    };
    (0..count)
        .map(|row| (0..ROW_CELLS).map(|column| cell(row, column)).collect())
        .map(|text: String| text.trim_end().to_string())
        .collect()
}

/// Runs the frames of `log` on a machine of its own, with no network behind it.
fn replay(log: &str) -> Machine {
    let log = parse(log).expect("the log is valid");
    let mut machine = booted();
    for (number, input) in (1..).zip(&log.frames) {
        for frame in log.arrivals.get(&number).into_iter().flatten() {
            machine.receive_network_frame(frame);
        }
        machine.run_frame(*input);
    }
    machine
}

#[test]
fn given_the_router_when_the_wifi_rom_runs_then_its_udp_and_tcp_data_come_back() {
    let (app, _) = run();
    let machine = app.machine().expect("a ROM runs");
    assert_eq!(machine.station(), Some(Station::Associated));
    assert_eq!(
        rows(machine, 7),
        [
            "init: ok",
            "join: ok",
            "address: 10.0.0.2",
            "name: 203.0.113.7",
            "udp: ping",
            "tcp: ping",
            "done",
        ]
    );
}

#[test]
fn given_the_log_of_a_run_when_it_is_replayed_without_a_network_then_the_state_is_the_same() {
    let (app, log) = run();
    let machine = app.machine().expect("a ROM runs");
    assert!(machine.save_state() == replay(&log).save_state());
}
