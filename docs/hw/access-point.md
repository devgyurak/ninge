# The virtual access point

Sources: GBATEK "DS Wifi IEEE802.11 Frames", "DS Wifi IEEE802.11 Managment Frames (Type=0)", "DS Wifi
IEEE802.11 Control and Data Frames (Type=1 and 2)"; IEEE 802.11-1999 (authentication, association,
acknowledgement); RFC 1042 (IP over 802 networks).
Used by: `crates/core/src/wireless/ap/`   Phase: 9 (#386)

The wireless block (`wireless.md`) needs something to talk to. ninge puts one access point on the air,
inside the core. It is not a model of a device: it is the smallest access point that a station which
follows 802.11 can join. On its other side are Ethernet frames, which the host carries (the frontend's
NAT) or a test scripts.

## Where it sits

- It is part of the machine: plain state, in the savestate, driven by the machine's own clock. It does
  no IO.
- **It is off unless the host turns it on.** Off, nothing is on the air: a scan finds nothing and every
  frame to a station goes unacknowledged. The host sets this before the first frame, and it is
  state.
- Frames from the host enter only between two video frames, like the buttons. Frames for the host are
  collected and handed over when it asks.

## The network

| Property | Value |
|---|---|
| Name (SSID) | `ninge` |
| Its address (BSSID) | `02 00 00 00 00 FE`, locally administered |
| Channel in its frames | 1 |
| Security | none (open system) |
| Rates | 1 and 2 Mbit/s, both basic |
| Beacon interval | 100 units of 1024 us |
| Stations | one |

All values are ours. The address is in the locally administered range, so it is no vendor's.

## Frames

A frame starts with frame control (type in bits 2-3, subtype in bits 4-7, "to DS" bit 8, "from DS" bit 9,
retry bit 11), a duration, three addresses and a sequence control, 24 bytes in all, then the body and a
4-byte check sequence. The check sequence is never built or checked: the air has no noise.

What the access point does with a frame from the station:

| Frame | Condition | Answer |
|---|---|---|
| Probe request | the name in it is empty or ours | probe response |
| Authentication | open system, sequence 1 | sequence 2, status 0; the station is authenticated |
| Authentication | another algorithm | sequence 2, status `0Dh` |
| Association or reassociation request | authenticated, the name is ours | status 0, id 1 (`C001h`); the station is associated |
| Association or reassociation request | another name | status 1 |
| Association or reassociation request | not authenticated | deauthentication, reason 9 |
| Disassociation | | none; the station is authenticated only |
| Deauthentication | | none; the station is unknown |
| Data to the DS | associated | none; it goes to the host (below) |
| Data to the DS | not associated | deauthentication, reason 7 |
| Data with no body, PS-Poll | | none |

A frame to the access point's own address is acknowledged, whether or not it is understood. A frame
with the retry bit and the sequence control of the one before it is acknowledged and not acted on.
A frame too short for its type, or with the encryption bit (bit 14) set, is acknowledged and dropped:
the network has no key. Nothing a program sends can panic the core.

Beacons and probe responses hold a timestamp, the beacon interval, the capability field (bit 0, ESS), the
name, the rates and the channel. A beacon also has a TIM, whose bit for id 1 is set while frames wait
for the station.

## Data

A data frame's body starts with the 8 bytes `AA AA 03 00 00 00` and an Ethernet type. The access point
turns it into an Ethernet frame and back:

| Ethernet | From the station | To the station |
|---|---|---|
| destination | address 3 | address 1 |
| source | address 2 | address 3 |
| type and payload | body from offset 6 | body from offset 6 |

A body that starts with other bytes is dropped. A frame from the host goes to the station only while it is
associated and the destination is its address or a group address. The largest payload is 1500 bytes.

## What waits for the station

Frames for the station wait in a queue and go out one at a time, whenever the station's radio can hear
them (`wireless.md`, "Receive"). Answers to its requests and data share the queue, in order.

- A frame to the station that is not acknowledged is sent again after 1024 us, up to 7 times, then
  dropped.
- While the radio is off or busy, a frame is not sent and no try is used up. A radio that goes off in
  the middle of a frame has not acknowledged it.
- The queue holds 64 frames. A frame that finds it full is dropped, as a real network drops it.
- The access point **does not go by the power-management bit**: GBATEK reports that the console's
  hardware tends to set it by itself. A sleeping radio does not hear, so its frames wait anyway.

The access point waits 50 us after another frame before it sends, our stand-in for the gap 802.11 puts
between two frames.

A beacon is not queued. It is due every 102,400 us and is lost if the radio cannot hear it.

## Savestate

The station's state, the queue, the time of the next beacon and the frames not yet handed to the host's
side are state, except the last: like the audio samples they are output, and a load drops them. The
host has up to 256 of them per video frame, far more than the radio can carry in one.

## Unverified

This is our own access point, so nothing here claims what some product does. Open points on what the
console's software expects:

- **Whether a program needs the TIM or answers to PS-Poll** beyond what is above. — `wireless/ap/` —
  a program that sleeps between beacons.
- **Whether a program insists on a channel** other than the one the beacon names. — `wireless/ap/`
