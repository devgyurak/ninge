// SPDX-License-Identifier: Apache-2.0
//! Ethernet, IPv4 and UDP as the router reads and writes them, over smoltcp's `wire` module.

use super::{ROUTER, ROUTER_MAC};
use smoltcp::phy::ChecksumCapabilities;
use smoltcp::wire::{
    ArpOperation, ArpPacket, ArpRepr, EthernetAddress, EthernetFrame, EthernetProtocol, IpProtocol,
    Ipv4Packet, Ipv4Repr, TcpPacket, UdpPacket, UdpRepr,
};
use std::net::{Ipv4Addr, SocketAddrV4};

/// The most data a datagram to the console holds: an Ethernet payload of 1500 bytes without the
/// IPv4 and UDP headers.
pub const MAX_DATA: usize = 1472;

const ETHERNET_HEADER: usize = 14;
const IPV4_HEADER: usize = 20;
const UDP_HEADER: usize = 8;

/// A frame of the console that the router has something to do with.
#[derive(Debug, PartialEq, Eq)]
pub enum Sent<'a> {
    /// ARP that asks for the router's address or tells it the console's.
    Router,
    /// A TCP segment; `opens` when it asks for a new connection.
    Tcp {
        from: SocketAddrV4,
        to: SocketAddrV4,
        opens: bool,
    },
    /// A UDP datagram, from the hardware address `mac`.
    Udp {
        mac: [u8; 6],
        from: SocketAddrV4,
        to: SocketAddrV4,
        data: &'a [u8],
    },
}

/// Reads a frame; `None` for one that is broken, a fragment, or of no interest.
pub fn read(frame: &[u8]) -> Option<Sent<'_>> {
    let ethernet = EthernetFrame::new_checked(frame).ok()?;
    match ethernet.ethertype() {
        EthernetProtocol::Arp => read_arp(ethernet.payload()),
        EthernetProtocol::Ipv4 => read_ipv4(ethernet.src_addr().0, ethernet.payload()),
        _ => None,
    }
}

/// Only what is for the router's own address: the console also asks for its own, to see that nobody
/// has it, and an answer to that would take the address away from it.
fn read_arp(payload: &[u8]) -> Option<Sent<'_>> {
    let ArpRepr::EthernetIpv4 {
        operation,
        target_protocol_addr,
        ..
    } = ArpRepr::parse(&ArpPacket::new_checked(payload).ok()?).ok()?
    else {
        return None;
    };
    let known = matches!(operation, ArpOperation::Request | ArpOperation::Reply);
    (known && target_protocol_addr == ROUTER).then_some(Sent::Router)
}

fn read_ipv4(mac: [u8; 6], packet: &[u8]) -> Option<Sent<'_>> {
    let ip = Ipv4Packet::new_checked(packet).ok()?;
    if ip.version() != 4 || !ip.verify_checksum() || ip.more_frags() || ip.frag_offset() != 0 {
        return None;
    }
    let (source, target) = (ip.src_addr(), ip.dst_addr());
    match ip.next_header() {
        IpProtocol::Tcp => {
            let segment = TcpPacket::new_checked(ip.payload()).ok()?;
            Some(Sent::Tcp {
                from: SocketAddrV4::new(source, segment.src_port()),
                to: SocketAddrV4::new(target, segment.dst_port()),
                opens: segment.syn() && !segment.ack(),
            })
        }
        IpProtocol::Udp => {
            let datagram = UdpPacket::new_checked(ip.payload()).ok()?;
            datagram
                .verify_checksum(&source.into(), &target.into())
                .then(|| Sent::Udp {
                    mac,
                    from: SocketAddrV4::new(source, datagram.src_port()),
                    to: SocketAddrV4::new(target, datagram.dst_port()),
                    data: datagram.payload(),
                })
        }
        _ => None,
    }
}

/// A datagram for the console at the hardware address `mac`, as an Ethernet frame. `None` when it
/// does not fit into one: the router makes no fragments.
pub fn datagram(
    mac: [u8; 6],
    from: SocketAddrV4,
    to: SocketAddrV4,
    data: &[u8],
) -> Option<Vec<u8>> {
    if data.len() > MAX_DATA {
        return None;
    }
    let mut frame = vec![0; ETHERNET_HEADER + IPV4_HEADER + UDP_HEADER + data.len()];
    let mut ethernet = EthernetFrame::new_unchecked(&mut frame);
    ethernet.set_dst_addr(EthernetAddress(mac));
    ethernet.set_src_addr(EthernetAddress(ROUTER_MAC));
    ethernet.set_ethertype(EthernetProtocol::Ipv4);
    let checksums = ChecksumCapabilities::default();
    let (source, target): (Ipv4Addr, Ipv4Addr) = (*from.ip(), *to.ip());
    let mut ip = Ipv4Packet::new_unchecked(ethernet.payload_mut());
    Ipv4Repr {
        src_addr: source,
        dst_addr: target,
        next_header: IpProtocol::Udp,
        payload_len: UDP_HEADER + data.len(),
        hop_limit: 64,
    }
    .emit(&mut ip, &checksums);
    UdpRepr {
        src_port: from.port(),
        dst_port: to.port(),
    }
    .emit(
        &mut UdpPacket::new_unchecked(ip.payload_mut()),
        &source.into(),
        &target.into(),
        data.len(),
        |payload| payload.copy_from_slice(data),
        &checksums,
    );
    Some(frame)
}
