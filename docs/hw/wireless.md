# Wireless: the ARM7's 802.11 hardware

Sources: GBATEK "DS Wireless Communications" and its chapters (I/O Map, Control, Interrupts,
Power-Down Registers, Receive Control, Receive Buffer, Receive Statistics, Transmit Control, Transmit
Buffers, Transmit Errors, Status, Timers, Configuration Ports, Baseband Chip, RF Chip, Unknown
Registers, Unused Registers, Initialization, Hardware Headers); GBATEK "DS Power Control"
(WIFIWAITCNT, POWCNT2); IEEE 802.11-1999 and 802.11b (frame timing).
Used by: `crates/core/src/wireless/`   Phase: 9 (#386)

The console has a 2.4 GHz 802.11b radio at 1 and 2 Mbit/s. The ARM7 drives it through a block of
halfword registers and 8 KiB of RAM that holds the frames going out and the ring of frames coming
in. What answers on the other end is `access-point.md`.

## Scope

In scope: what a program needs to join an access point and exchange data. Out of scope (plan §1.2):
the multiplayer exchange (the CMD and REPLY slots, their timers and error counters), the WEP engine
and the DMA start on a wireless interrupt. Their registers hold what is written, and nothing is sent.

## Address map

ARM7 only. The hardware fills two 32 KiB windows, which differ only in their wait states: WS0 at
`0480_0000h` and WS1 at `0480_8000h`. Each has the same content:

| Offset in the window | Content |
|---|---|
| `0000h`-`0FFFh` | registers |
| `1000h`-`1FFFh` | registers, mirror |
| `2000h`-`3FFFh` | nothing: reads `FFFFh` |
| `4000h`-`5FFFh` | wireless RAM (8 KiB) |
| `6000h`-`7FFFh` | registers, mirrored twice |

Programs use the registers at `0480_8000h` and the RAM at `0480_4000h`. `0481_0000h` and up reads 0.

- The bus is 16 bits wide. A word access is two halfword accesses, the lower address first.
- **A byte write is ignored**, in the registers and in the RAM. A byte read is a halfword read that
  returns one of its bytes, with the halfword's side effects.
- A register address nothing uses reads `FFFFh`.
- A read of a write-only register returns another port: `070h` the last word read through `060h`;
  `078h` port `068h`; `0ACh`, `0AEh` and `20Ch` port `09Ch`; `0B4h` port `0B6h`; `158h` port `15Ch`;
  `178h` port `17Ch`; `21Ch` port `010h`; `298h` and `2B0h` port `084h`; `2A8h` port `238h`; `15Ah`
  and `228h` read 0.
- The mirrors of `060h` are passive: they return the last word read, without reading a new one.

The RAM is not cleared at power-on on the hardware; the model starts it at zero.

### Power and wait states

POWCNT2 bit 1 (`sound-registers.md`) powers the block. While it is 0 the registers, the RAM and
WIFIWAITCNT do not answer: a read gives 0 and a write is dropped. What they hold is kept.

WIFIWAITCNT (`0400_0206h`, ARM7 only; the ARM9 has another register at this address) sets how long a
halfword access takes, in 33 MHz cycles:

| Bits | Meaning |
|---|---|
| 0-1 | WS0, first access: 10, 8, 6, 18 |
| 2 | WS0, following accesses: 6, 4 |
| 3-4 | WS1, first access: 10, 8, 6, 18 |
| 5 | WS1, following accesses: 10, 4 |
| 6-15 | zero |

The firmware leaves it at `0030h`, and the model starts there. A word is a first and a following access.

## Registers

Offsets are from `0480_8000h`. "Mask" is the bits a program can write and read back. The registers
GBATEK calls internal or unknown are stored under their mask and do nothing.

| Offset | Name | Mask | Reset | Meaning |
|---|---|---|---|---|
| `000h` | W_ID | read-only | `1440h` | chip of the original console |
| `004h` | W_MODE_RST | `9FFFh` | 0 | bit 0: the transmitter's master enable; 13, 14 (write): reset (below) |
| `006h` | W_MODE_WEP | `007Fh` | 0 | software mode, WEP key size |
| `008h` | W_TXSTATCNT | `FFFFh` | 0 | bit 15: report beacons sent |
| `010h` | W_IF | write 1 clears | 0 | interrupt flags |
| `012h` | W_IE | `FFFFh` | 0 | interrupt enable |
| `018h`-`01Ch` | W_MACADDR | `FFFFh` | 0 | the station's own address, three halfwords |
| `020h`-`024h` | W_BSSID | `FFFFh` | 0 | the network's address |
| `028h` / `02Ah` | W_AID_LOW / FULL | `000Fh` / `07FFh` | 0 | association id |
| `02Ch` | W_TX_RETRYLIMIT | `FFFFh` | `0707h` | bits 0-7: retries left |
| `030h` | W_RXCNT | `FF0Eh` | 0 | bit 15: receive; bit 0 (write): empty the ring |
| `036h` | W_POWER_US | `0003h` | 1 | bit 0: stop the 22 MHz clock |
| `038h` | W_POWER_TX | `0007h` | 3 | bit 0: wake at IRQ 15; bit 1: stay awake at IRQ 13 |
| `03Ch` | W_POWERSTATE | `0003h` | `0200h` | bit 1: ask for power; bit 9 (read): off |
| `040h` | W_POWERFORCE | `8001h` | 0 | bit 15: put bit 0 in W_POWERSTATE bit 9 |
| `044h` | W_RANDOM | read-only | | 11-bit random number |
| `050h` / `052h` | W_RXBUF_BEGIN / END | `FFFFh` | `4000h` / `4800h` | the ring, as byte offsets (bits 1-12 count) |
| `054h` | W_RXBUF_WRCSR | read-only | 0 | where the next frame goes, in halfwords |
| `056h` | W_RXBUF_WR_ADDR | `0FFFh` | 0 | copied to WRCSR by W_RXCNT bit 0 |
| `058h` | W_RXBUF_RD_ADDR | `1FFEh` | 0 | where `060h` reads, in bytes |
| `05Ah` | W_RXBUF_READCSR | `0FFFh` | 0 | how far the program has read, in halfwords |
| `05Ch` | W_RXBUF_COUNT | `0FFFh` | 0 | counts reads of `060h` down; IRQ 9 at 0 |
| `060h` | W_RXBUF_RD_DATA | read-only | | the halfword at RD_ADDR |
| `062h` / `064h` | W_RXBUF_GAP / GAPDISP | `1FFEh` / `0FFFh` | 0 | a gap RD_ADDR jumps over |
| `068h` | W_TXBUF_WR_ADDR | `1FFEh` | 0 | where `070h` writes, in bytes |
| `06Ch` | W_TXBUF_COUNT | `0FFFh` | 0 | counts writes of `070h` down; IRQ 8 at 0 |
| `070h` | W_TXBUF_WR_DATA | write-only | | stores a halfword at WR_ADDR |
| `074h` / `076h` | W_TXBUF_GAP / GAPDISP | `1FFEh` / `0FFFh` | 0 | a gap WR_ADDR jumps over |
| `080h` | W_TXBUF_BEACON | `FFFFh` | 0 | beacon slot |
| `084h` | W_TXBUF_TIM | `00FFh` | 0 | where the TIM is in the beacon |
| `088h` / `08Eh` | W_LISTENCOUNT / LISTENINT | `00FFh` | 0 | beacons between two listens |
| `08Ch` | W_BEACONINT | `03FFh` | `0064h` | beacon interval |
| `090h`-`098h` | W_TXBUF_CMD, REPLY1, REPLY2 | `FFFFh`, `FFFFh`, read-only | 0 | multiplayer: stored only |
| `0A0h`, `0A4h`, `0A8h` | W_TXBUF_LOC1-3 | `FFFFh` | 0 | the three transmit slots |
| `0ACh` / `0AEh` | W_TXREQ_RESET / SET | write-only | | clear or set bits 0-3 of `0B0h` |
| `0B0h` | W_TXREQ_READ | read-only | `0010h` | slots asked for |
| `0B4h` | W_TXBUF_RESET | write-only | | clears bit 15 of the slots named |
| `0B6h` | W_TXBUSY | read-only | 0 | slots waiting or on the air |
| `0B8h` | W_TXSTAT | read-only | 0 | result of the last transmission |
| `0BCh` | W_PREAMBLE | `0003h` | 1 | bit 2 (write): short preamble at 2 Mbit/s |
| `0D0h` | W_RXFILTER | `1FFFh` | `0401h` | which frames are kept |
| `0DAh` | W_RX_LEN_CROP | `FFFFh` | `0602h` | halfwords taken off the received length |
| `0E0h` | W_RXFILTER2 | `000Fh` | 8 | stored only |
| `0E8h` | W_US_COUNTCNT | 1 | 0 | bit 0: run the microsecond counter |
| `0EAh` | W_US_COMPARECNT | 1 | 0 | bit 0: beacon interrupts; bit 1 (write): IRQ 14 now |
| `0F0h`-`0F6h` | W_US_COMPARE | `FC00h`, `FFFFh` x3 | all ones | 64-bit compare value |
| `0F8h`-`0FEh` | W_US_COUNT | `FFFFh` | 0 | 64-bit microsecond counter |
| `10Ch` | W_CONTENTFREE | `FFFFh` | 0 | counts microseconds down to 0 |
| `110h` | W_PRE_BEACON | `FFFFh` | 0 | microseconds from IRQ 15 to IRQ 14 |
| `11Ch` | W_BEACON_COUNT | `FFFFh` | 0 | counts down to the beacon |
| `134h` | W_POST_BEACON | `FFFFh` | `FFFFh` | counts down to IRQ 13 |
| `158h`-`168h` | baseband port | below | | |
| `17Ch`-`184h` | RF port | below | | |
| `194h` | W_TX_HDR_CNT | `0007h` | 0 | bits 0, 2: leave the 802.11 header alone |
| `19Ch` | W_RF_PINS | read-only | 4 | state of the radio's pins |
| `1A8h`-`1BFh` | receive statistics | below | 0 | |
| `1C0h` | W_TX_ERR_COUNT | `00FFh` | 0 | failed transmissions; a read clears it |
| `1C4h` | W_RX_COUNT | read-only | 0 | frames heard (low byte), in error (high byte); a read clears it |
| `210h` | W_TX_SEQNO | read-only | 0 | 12-bit sequence number |
| `214h` | W_RF_STATUS | read-only | 9 | state of the radio (below) |
| `21Ch` | W_IF_SET | write-only | | sets bits of W_IF, except bit 10 |
| `220h` | W_RAM_DISABLE | `FFFFh` | 0 | bits 0-1: the RAM does not answer the CPU |
| `268h` | W_RXTX_ADDR | read-only | 5 | halfword the radio is at |

The registers below are stored and nothing else in the model, except where a later section names one.
GBATEK gives their masks and reset values, and knows no meaning or only a guess for most. `120h`-`154h` are
settings for the radio that the program copies from the firmware.

| Offsets | Mask | Reset |
|---|---|---|
| `00Ah` `032h` `0C0h` `0C4h` `118h` `124h` `128h` `140h` `190h` `1A4h` `1AAh` `1AEh` `1B2h` `1B6h` `1BCh` `1BEh` `1D2h`-`1DEh` `238h` `244h` `248h` `2A0h` `2F0h`-`2F6h` | `FFFFh` | 0 |
| `1B0h` `1B4h` `1B8h` `1BAh` | `00FFh` | 0 |
| `1D0h` | `FF00h` | 0 |
| `048h` `1F0h` | `0003h` | 0 |
| `02Eh` `2C0h` | `0001h` | 0 |
| `198h` / `1A0h` / `2B4h` | `000Fh` / `0933h` / `0103h` | 0 |
| `09Ch` | `FFFFh` | `0050h` |
| `0D4h` `1A2h` | `0003h` | 1 |
| `0D8h` / `0ECh` / `0EEh` | `0FFFh` / `3F1Fh` / `0001h` | `0004h` / `3F03h` / `0001h` |
| `120h` / `122h` | `81FFh` / `FFFFh` | `0048h` / `4840h` |
| `130h` / `132h` | `0FFFh` / `8FFFh` | `0142h` / `8064h` |
| `142h` / `144h` | `FFFFh` / `00FFh` | `2443h` / `0042h` |
| `146h` `148h` `14Ah` | `00FFh` | `0016h` |
| `14Ch` / `150h` / `154h` | `FFFFh` / `FF3Fh` / `7A7Fh` | `162Ch` / `0204h` / `0058h` |
| `160h` / `184h` | `4100h` / `413Fh` | `0100h` / `0018h` |
| `17Ch` / `17Eh` | `FFFFh` | `0800h` / `C008h` |
| `224h` / `230h` / `234h` / `278h` | `0003h` / `00FFh` / `0EFFh` / `FFFFh` | `0003h` / `0047h` / `0EFFh` / `000Fh` |
| `126h` / `12Ah` / `15Ch` | read-only | `0080h` / `1000h` / `00B5h` |
| `16Ah` `274h` / `27Ch` `2C4h` | read-only | `0001h` / `000Ah` |
| `260h` / `2A2h` / `2ACh` | read-only | `0FEFh` / `7FFFh` / `0038h` |
| `034h` `0BAh` `0C8h` `100h`-`106h` `15Eh` `170h`-`176h` `180h` `204h` `208h` `23Ch` `24Ch` `24Eh` `250h` `258h` `25Ch` `264h` `270h` `2A4h` `2B8h` `2C8h` `2CCh` | read-only | 0 |

**W_TXBUF_RESET** takes the frame from a slot by bit: 0 LOC1, 1 CMD, 2 LOC2, 3 LOC3, 6 REPLY2, 7 REPLY1.

### Resets in W_MODE_RST

- Bit 0 from 0 to 1: W_RF_PINS becomes `0046h` and W_RF_STATUS 9 (idle).
- Writing bit 13: puts W_RXBUF_WR_ADDR, the two multiplayer time registers, `1A4h` and `278h` back to
  their reset values.
- Writing bit 14: puts `006h`-`00Ah`, W_MACADDR, W_BSSID, both AIDs, the retry limit, `02Eh`,
  W_RXBUF_BEGIN and END, W_TXBUF_TIM, W_PREAMBLE, both receive filters, `0D4h`, `0ECh`, `194h`, `198h`,
  `1A2h`, `224h` and `230h` back to their reset values.

## Interrupts

W_IF has a flag per cause:

| Bit | Cause |
|---|---|
| 0 | a frame is in the ring |
| 1 | a transmission ended (each try) |
| 2 / 4 | a receive statistic went up / reached 80h |
| 3 / 5 | the transmit error count went up / reached 80h |
| 6 / 7 | a reception / transmission started (its preamble is over) |
| 8 / 9 | W_TXBUF_COUNT / W_RXBUF_COUNT reached 0 |
| 11 | the radio has power |
| 12 | multiplayer exchange over (never raised by the model) |
| 13 / 14 / 15 | after the beacon / beacon / before the beacon |

Writing 1 to a bit clears it. Bits 4 and 5 clear only when no counter is at 80h or more.

**The ARM7's IF bit 24 is an edge.** It is set only when `W_IF & W_IE` goes from zero to non-zero,
whichever of the two changed. While it stays non-zero no further interrupt comes, so a handler must
clear every enabled flag before it returns.

## Clock and timers

The block has a 22 MHz oscillator of its own, divided by 22 into microseconds. **Model:** microseconds
are derived from the master clock (67,027,964 cycles a second), so that the block is deterministic.
On hardware the two clocks drift against each other. Microsecond `k` starts at the first master cycle at
or after `k * 67027964 / 1000000`.

- **W_US_COUNT** counts up while W_US_COUNTCNT bit 0 is 1 and W_POWER_US bit 0 is 0.
- **A tick** happens each time its low 10 bits wrap to 0, about once a millisecond (1024 us). It
  takes one off W_BEACON_COUNT and W_POST_BEACON. A counter already at 0 stays there.
- W_POST_BEACON reaching 0 raises IRQ 13 (after the beacon), whatever W_US_COMPARECNT says. If
  W_POWER_TX bit 1 is 0 the radio also goes to sleep, as W_POWERFORCE = `8001h` does.
- W_BEACON_COUNT reaching 0 is the beacon time. It is reloaded from W_BEACONINT at once, so it
  is never seen at 0.
- W_US_COUNT reaching W_US_COMPARE is a beacon time too, if W_US_COMPARECNT bit 0 is 1. The compare
  value has no bits below 1024, so it can only match at a tick.
- **At a beacon time** with W_US_COMPARECNT bit 0 set: IRQ 14; W_POST_BEACON becomes `FFFFh`; bits 0, 2 and
  3 of W_TXREQ_READ clear; W_LISTENCOUNT goes down by one, reloaded from W_LISTENINT first if it was
  0; and the beacon slot is sent if its bit 15 is set.
  A beacon time by the compare value reloads W_BEACON_COUNT too.
- Writing W_US_COMPARECNT bit 1 does the same at once, whatever bit 0 is, without the reload.
- Writing 1 to bit 0 of W_US_COMPARE holds the beacon interrupts back until the count reaches the
  compare value. W_BEACON_COUNT goes on meanwhile.
- **IRQ 15** comes W_PRE_BEACON microseconds before W_BEACON_COUNT reaches 0, if W_US_COMPARECNT bit 0
  is 1. If W_POWER_TX bit 0 is 1 it wakes the radio: W_POWERSTATE bit 9 clears, W_RF_STATUS is 1.
- W_CONTENTFREE counts microseconds down to 0 at all times.

### W_RANDOM

An 11-bit value changes every 33 MHz cycle: `X = (X & 1) ^ (X rotated left by 1)`. A read returns the
value latched by the previous read and latches the current one. The sequence has 5FDh values.

## Power

The radio sends and receives only while W_POWERSTATE bit 9 is 0. Setting bit 1 asks for power: with
W_POWER_US bit 0 clear and W_MODE_RST bit 0 set, bit 9 clears and IRQ 11 is raised. A request made
earlier waits for those two. W_POWERFORCE = `8001h` turns the radio off at once: bit 9 is set, bit 1
clears, W_TXREQ_READ is 0, W_RF_PINS `0046h`, W_RF_STATUS 9.

W_RF_STATUS while it runs: 1 waiting to receive, 3 sending, 6 receiving, 8 acknowledging, 9 idle.
W_RF_PINS follows it: `0084h` waiting, `0087h` receiving, `0046h` sending, acknowledging or idle.

## Baseband and RF chips

Two more chips sit behind serial ports. Software fills them from the firmware's tables.

- **Baseband**: W_BB_CNT (`158h`) bits 0-7 are the register and bits 12-15 the direction, 5 to write the byte
  in W_BB_WRITE (`15Ah`) and 6 to read one into W_BB_READ (`15Ch`). Registers `01h`-`0Ch`, `13h`-`15h`,
  `1Bh`-`26h`, `28h`-`4Ch`, `4Eh`-`5Ch`, `62h`, `63h`, `65h`, `67h` and `68h` hold what is written;
  `00h` reads `6Dh`, `5Dh` reads `01h`, `64h` reads `FFh`, and the others read 0. The port does
  nothing while W_BB_POWER (`168h`, mask `800Fh`, reset `800Dh`) bit 15 or W_POWER_US bit 0 is 1.
- **RF** (the type 2 chip our firmware names): writing W_RF_DATA2 (`17Ch`) starts a transfer. Bits 2-6 are the
  register, bit 7 is 1 to read, and the 18 bits of data are W_RF_DATA1 (`17Eh`) with bits 0-1 of
  `17Ch` on top.
- Both ports finish at once: their busy flags (`15Eh`, `180h`) read 0.

**The radio has no channel in the model.** The tables that select one are zero in our firmware
(`firmware.md`), and the access point is heard whatever the chips hold.

## Transmit

A frame in wireless RAM is a 12-byte hardware header, the 802.11 header, the body and room for the
4-byte check sequence:

| Offset | Size | Field |
|---|---|---|
| `00h` | 2 | status, written by the hardware: 1 sent, 3 failed |
| `02h` | 2 | not used here |
| `04h` | 1 | 0: use W_TX_SEQNO; 1 or 2: do not; above 2: an error |
| `05h` | 1 | written 0 |
| `08h` | 1 | rate: `14h` is 2 Mbit/s, anything else 1 Mbit/s |
| `0Ah` | 2 | length in bytes of header, body and check sequence (14 bits) |

A program puts the frame's halfword address and bit 15 in one of W_TXBUF_LOC1-3 and sets its bit in
W_TXREQ_SET (0, 2, 3 for LOC1, LOC2, LOC3). The slot is sent when both are set, W_MODE_RST bit 0 is 1,
the radio has power and nothing is on the air. LOC3 goes first, LOC1 last. W_TXBUSY shows the slots
still to go.

1. The preamble: 192 us long; 96 us if the short one is chosen and the rate is 2 Mbit/s.
2. IRQ 7. If the sequence number is the hardware's (slot bit 13 clear, header byte `04h` 0,
   W_TX_HDR_CNT bit 2 clear) it goes into the frame, in RAM too, and W_TX_SEQNO goes up.
3. The data: 4 us a byte at 2 Mbit/s, 8 us at 1 Mbit/s.
4. A frame to a group address is done. For any other the sender waits for an acknowledgement, which
   comes 10 us later and takes a preamble and 14 bytes.
5. IRQ 1. The status in RAM is 1 and W_TXSTAT is `0001h`, plus `1000h` for LOC2 or `2000h` for LOC3,
   plus `0700h` if slot bit 12 was set. Bit 15 of the slot clears.

**No acknowledgement**: W_TX_ERR_COUNT goes up (IRQ 3, and IRQ 5 at 80h), IRQ 1 is raised for the try,
and if the low byte of W_TX_RETRYLIMIT is not 0 it goes down by one and the frame is sent again with the
same sequence number and the retry bit (802.11 bit 11) set. At 0 the frame has failed: the
status is 3 and W_TXSTAT has bit 1 as well as bit 0.

**The beacon slot** is sent at each beacon time. Its body's first 8 bytes go out as W_US_COUNT; the
RAM keeps the program's bytes. **Model:** the count is the one at the moment the first of them goes out. It
raises IRQ 7, and IRQ 1 with W_TXSTAT `0301h` only if W_TXSTATCNT bit 15 is set. Bit 15 of the slot stays.
If its frame is for one station and nobody acknowledges it, it is sent again without end:
W_TX_ERR_COUNT goes up and IRQ 5 comes at 80h, but not IRQ 3, and W_TX_RETRYLIMIT is not used.

The register window at `068h`-`076h` writes the RAM a halfword at a time: a write to `070h` stores at
WR_ADDR, adds 2, and if that gives W_TXBUF_GAP adds twice W_TXBUF_GAPDISP.

## Receive

Frames go into a ring in wireless RAM between W_RXBUF_BEGIN and W_RXBUF_END: WRCSR is where the hardware
writes next and READCSR where the program reads; equal means empty.

The radio hears a frame when it has power, W_RXCNT bit 15 is 1, W_RXFILTER is not 0 and it is not
sending. By the first address of the frame:

- the station's own address: kept, and **acknowledged by the hardware**;
- a group address (bit 0 of the first byte): kept if the frame's BSSID is W_BSSID or W_RXFILTER bit 0
  is 1;
- anything else is dropped.

A frame with no body is kept only if W_RXFILTER bit 8 is 1. An acknowledgement never reaches the ring.

1. The preamble, then IRQ 6 and W_RF_STATUS 6.
2. The data, at its rate.
3. The frame is stored at WRCSR behind a 12-byte header, WRCSR moves past it to the next multiple of 4
   bytes, and IRQ 0 is raised.
4. The acknowledgement goes out, for a frame to the station.

The receive header:

| Offset | Size | Field |
|---|---|---|
| `00h` | 2 | bits 0-3: 0 management, 1 beacon, 5 control, 8 data, Fh no body; bit 4: 1; bit 15: the BSSID is W_BSSID |
| `02h` | 2 | `0040h` |
| `04h` | 2 | not written |
| `06h` | 2 | rate in 100 kbit/s: 10 or 20 |
| `08h` | 2 | length with the check sequence, less twice the low byte of W_RX_LEN_CROP: header and body |
| `0Ah` | 2 | signal strength, highest and lowest |

A frame that does not fit between WRCSR and READCSR is lost and counted (statistic 3), and is not
acknowledged. Every address that runs past END goes on at BEGIN.

A read of `060h` returns the halfword at RD_ADDR and adds 2; at END it goes to BEGIN, and then at
W_RXBUF_GAP it adds twice W_RXBUF_GAPDISP (with END wrapping again).

### Statistics

Thirteen 8-bit counters at `1B0h`-`1BFh`. The model counts two: 3 (`1B4h`, no room in the ring) and 6
(`1B7h`, received, frames for another station included). W_RX_COUNT goes up with both. A read of the halfword clears it. A counter going up sets its bit in `1A8h` and raises
IRQ 2 if the bit is set in `1AAh`; `1ACh` shows bit 7 of each counter, and IRQ 4 comes when one gets there with
its bit set in `1AEh`.

## Savestate

The registers, the RAM, both chips, the latched random value, the frame on the air and the time of
each event are state. Event times are kept, so a load queues the events where they were
(`scheduler.md`, "Savestate checks").

## Unverified

- **The RAM at power-on** is 0; on hardware it holds anything. — `wireless/mod.rs`
- **Which moment's count a beacon's timestamp is.** — `wireless/transmit.rs`
- **The microsecond clock derived from the master clock.** — `wireless/clock.rs` — a model choice; the
  real oscillator is independent.
- **What the block does with POWCNT2 bit 1 clear** (reads 0, drops writes, keeps its state; a frame on
  the air goes on). — `wireless/mod.rs` — a test ROM on hardware.
- **Turning the radio off ends the request for it** (W_POWERSTATE bit 1). If the bit stayed, the next
  write of W_MODE_RST would turn the radio on again. — `wireless/power.rs`
- **The locked RAM reads `FFFFh`** (W_RAM_DISABLE bits 0-1), as nothing does; GBATEK says only that it is
  locked. — `wireless/mod.rs`
- **The chips' registers at power-on** are 0. — `wireless/chips.rs`
- **W_RANDOM's place in its sequence at power-on.** — `wireless/random.rs`
- **A DMA transfer and an opcode fetch in the wireless block** are timed like the other registers', not
  with WIFIWAITCNT's waits. — `bus/access/mod.rs`
- **What still happens while W_US_COMPARE bit 0 holds beacons back**: the reload does, and nothing else
  of a beacon time. — `wireless/clock.rs`
- **A listen interval of 0** wraps the 8-bit W_LISTENCOUNT to `FFh`. — `wireless/clock.rs`
- **The warning before a beacon that is already past** when the counters are set does not
  come. — `wireless/clock.rs`
- **The baseband and RF transfers take no time**, and their busy flags never show. GBATEK gives no
  length. — `wireless/chips.rs` — time them on hardware.
- **W_POWERSTATE's change is immediate**, and W_POWERFORCE = `8000h` turns the radio on at once with no
  interrupt; GBATEK calls it delayed and says it leaves the hardware confused. — `wireless/power.rs`
- **A slot starts as soon as it may.** The hardware waits for a quiet channel and a random backoff.
  The gap between retries is the same: only the time the missing acknowledgement would have
  taken. — `wireless/transmit.rs`
- **IRQ 1 comes after the acknowledgement**, not at the end of the data. — `wireless/transmit.rs`
- **Header byte `04h` above 2**: the frame is sent and W_TXSTAT bit 1 is set. — `wireless/transmit.rs`
- **The whole frame is written to the ring at its end**; the hardware writes it as it arrives, and
  W_RXTX_ADDR follows. The model leaves W_RXTX_ADDR alone. — `wireless/receive.rs`
- **The filter bits** of W_RXFILTER other than 0 and 8, and all of W_RXFILTER2, do nothing: GBATEK does not
  know them. — `wireless/receive.rs`
- **A frame that finds the ring full is not acknowledged.** — `wireless/receive.rs`
- **The signal strength** is a constant of ours. — `wireless/receive.rs`
- **No channel** (see "Baseband and RF chips"): our simplification, not hardware behavior.
