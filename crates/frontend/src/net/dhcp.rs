// SPDX-License-Identifier: Apache-2.0
//! The DHCP server (RFC 2131) of a network with one console: it always offers the same address.

use super::{CONSOLE, MASK, ROUTER, wire};
use smoltcp::wire::{DhcpMessageType, DhcpPacket, DhcpRepr};
use std::net::{Ipv4Addr, SocketAddrV4};

/// The port of a DHCP server.
pub const SERVER_PORT: u16 = 67;
/// The port of its clients.
const CLIENT_PORT: u16 = 68;
/// How long the address is lent, in seconds. It is never given to anyone else.
const LEASE: u32 = 24 * 60 * 60;

/// The answer to the message `data` from the console at `mac`: an offer, an acknowledgement, or a
/// refusal when it asks for an address that is not its own here. `None` when there is none.
pub fn answer(mac: [u8; 6], data: &[u8]) -> Option<Vec<u8>> {
    let packet = DhcpPacket::new_checked(data).ok()?;
    let asked = DhcpRepr::parse(&packet).ok()?;
    let message_type = match asked.message_type {
        DhcpMessageType::Discover => DhcpMessageType::Offer,
        DhcpMessageType::Request => {
            // A renewal has the address in the header instead of the option.
            let wanted = asked.requested_ip.unwrap_or(asked.client_ip);
            // An answer to another server's offer is not for this one.
            let ours = asked
                .server_identifier
                .is_none_or(|server| server == ROUTER);
            match (ours, wanted == CONSOLE) {
                (false, _) => return None,
                (true, true) => DhcpMessageType::Ack,
                (true, false) => DhcpMessageType::Nak,
            }
        }
        _ => return None,
    };
    let granted = message_type != DhcpMessageType::Nak;
    let reply = DhcpRepr {
        message_type,
        transaction_id: asked.transaction_id,
        secs: 0,
        client_hardware_address: asked.client_hardware_address,
        client_ip: Ipv4Addr::UNSPECIFIED,
        your_ip: if granted {
            CONSOLE
        } else {
            Ipv4Addr::UNSPECIFIED
        },
        server_ip: Ipv4Addr::UNSPECIFIED,
        router: granted.then_some(ROUTER),
        subnet_mask: granted.then_some(MASK),
        relay_agent_ip: Ipv4Addr::UNSPECIFIED,
        broadcast: asked.broadcast,
        requested_ip: None,
        client_identifier: None,
        server_identifier: Some(ROUTER),
        parameter_request_list: None,
        dns_servers: granted.then(|| [ROUTER].into_iter().collect()),
        max_size: None,
        lease_duration: granted.then_some(LEASE),
        renew_duration: None,
        rebind_duration: None,
        additional_options: &[],
    };
    let mut bytes = vec![0; reply.buffer_len()];
    reply
        .emit(&mut DhcpPacket::new_unchecked(&mut bytes))
        .ok()?;
    wire::datagram(
        mac,
        SocketAddrV4::new(ROUTER, SERVER_PORT),
        SocketAddrV4::new(Ipv4Addr::BROADCAST, CLIENT_PORT),
        &bytes,
    )
}
