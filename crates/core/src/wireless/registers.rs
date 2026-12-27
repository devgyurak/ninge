// SPDX-License-Identifier: Apache-2.0
//! The wireless block's registers (`docs/hw/wireless.md`, "Registers"): which offsets hold one, which
//! bits exist and which a program can write, and the values at power-on.

/// Bytes of the register window that hold registers; past it nothing answers up to its end.
pub(super) const REGISTERS_BYTES: u16 = 0x300;
/// Halfwords the model stores.
pub(super) const REGISTERS: usize = REGISTERS_BYTES as usize / 2;

pub(super) const W_ID: u16 = 0x000;
pub(super) const W_MODE_RST: u16 = 0x004;
pub(super) const W_IF: u16 = 0x010;
pub(super) const W_IE: u16 = 0x012;
pub(super) const W_TXSTATCNT: u16 = 0x008;
pub(super) const W_MACADDR: u16 = 0x018;
pub(super) const W_BSSID: u16 = 0x020;
pub(super) const W_TX_RETRYLIMIT: u16 = 0x02C;
pub(super) const W_RXCNT: u16 = 0x030;
pub(super) const W_POWER_US: u16 = 0x036;
pub(super) const W_POWER_TX: u16 = 0x038;
pub(super) const W_POWERSTATE: u16 = 0x03C;
pub(super) const W_POWERFORCE: u16 = 0x040;
pub(super) const W_RANDOM: u16 = 0x044;
pub(super) const W_RXBUF_BEGIN: u16 = 0x050;
pub(super) const W_RXBUF_END: u16 = 0x052;
pub(super) const W_RXBUF_WRCSR: u16 = 0x054;
pub(super) const W_RXBUF_WR_ADDR: u16 = 0x056;
pub(super) const W_RXBUF_RD_ADDR: u16 = 0x058;
pub(super) const W_RXBUF_READCSR: u16 = 0x05A;
pub(super) const W_RXBUF_COUNT: u16 = 0x05C;
pub(super) const W_RXBUF_RD_DATA: u16 = 0x060;
pub(super) const W_RXBUF_GAP: u16 = 0x062;
pub(super) const W_RXBUF_GAPDISP: u16 = 0x064;
pub(super) const W_TXBUF_WR_ADDR: u16 = 0x068;
pub(super) const W_TXBUF_COUNT: u16 = 0x06C;
pub(super) const W_TXBUF_WR_DATA: u16 = 0x070;
pub(super) const W_TXBUF_GAP: u16 = 0x074;
pub(super) const W_TXBUF_GAPDISP: u16 = 0x076;
pub(super) const W_TXBUF_BEACON: u16 = 0x080;
pub(super) const W_TXBUF_TIM: u16 = 0x084;
pub(super) const W_LISTENCOUNT: u16 = 0x088;
pub(super) const W_BEACONINT: u16 = 0x08C;
pub(super) const W_LISTENINT: u16 = 0x08E;
pub(super) const W_TXBUF_CMD: u16 = 0x090;
pub(super) const W_TXBUF_REPLY1: u16 = 0x094;
pub(super) const W_TXBUF_REPLY2: u16 = 0x098;
pub(super) const W_TXBUF_LOC1: u16 = 0x0A0;
pub(super) const W_TXBUF_LOC2: u16 = 0x0A4;
pub(super) const W_TXBUF_LOC3: u16 = 0x0A8;
pub(super) const W_TXREQ_RESET: u16 = 0x0AC;
pub(super) const W_TXREQ_SET: u16 = 0x0AE;
pub(super) const W_TXREQ_READ: u16 = 0x0B0;
pub(super) const W_TXBUF_RESET: u16 = 0x0B4;
pub(super) const W_TXBUSY: u16 = 0x0B6;
pub(super) const W_TXSTAT: u16 = 0x0B8;
pub(super) const W_PREAMBLE: u16 = 0x0BC;
pub(super) const W_RXFILTER: u16 = 0x0D0;
pub(super) const W_RX_LEN_CROP: u16 = 0x0DA;
pub(super) const W_US_COUNTCNT: u16 = 0x0E8;
pub(super) const W_US_COMPARECNT: u16 = 0x0EA;
/// The first halfwords of the two 64-bit registers.
pub(super) const W_US_COMPARE: u16 = 0x0F0;
pub(super) const W_US_COUNT: u16 = 0x0F8;
pub(super) const W_CONTENTFREE: u16 = 0x10C;
pub(super) const W_PRE_BEACON: u16 = 0x110;
pub(super) const W_BEACON_COUNT: u16 = 0x11C;
pub(super) const W_POST_BEACON: u16 = 0x134;
pub(super) const W_BB_CNT: u16 = 0x158;
pub(super) const W_BB_WRITE: u16 = 0x15A;
pub(super) const W_BB_READ: u16 = 0x15C;
pub(super) const W_BB_POWER: u16 = 0x168;
pub(super) const W_RF_DATA2: u16 = 0x17C;
pub(super) const W_RF_DATA1: u16 = 0x17E;
pub(super) const W_TX_HDR_CNT: u16 = 0x194;
pub(super) const W_RF_PINS: u16 = 0x19C;
pub(super) const W_RXSTAT_INC_IF: u16 = 0x1A8;
pub(super) const W_RXSTAT_INC_IE: u16 = 0x1AA;
pub(super) const W_RXSTAT_OVF_IE: u16 = 0x1AE;
pub(super) const W_RXSTAT_OVF_IF: u16 = 0x1AC;
/// The first and last halfwords of the receive statistics.
pub(super) const W_RXSTAT: u16 = 0x1B0;
pub(super) const W_RXSTAT_LAST: u16 = 0x1BE;
pub(super) const W_TX_ERR_COUNT: u16 = 0x1C0;
pub(super) const W_RX_COUNT: u16 = 0x1C4;
/// The first and last halfwords of the multiplayer error counters.
pub(super) const W_CMD_STAT: u16 = 0x1D0;
pub(super) const W_CMD_STAT_LAST: u16 = 0x1DE;
pub(super) const W_TX_SEQNO: u16 = 0x210;
pub(super) const W_RF_STATUS: u16 = 0x214;
pub(super) const W_IF_SET: u16 = 0x21C;
pub(super) const W_RAM_DISABLE: u16 = 0x220;

/// One register: its offset, the bits that exist in it, the bits a program can write, and its value
/// at power-on.
type Spec = (u16, u16, u16, u16);

/// A register a program can write and read back under one mask.
const fn rw(offset: u16, mask: u16, reset: u16) -> Spec {
    (offset, mask | reset, mask, reset)
}

/// A register only the hardware changes, within `bits`.
const fn ro(offset: u16, bits: u16, reset: u16) -> Spec {
    (offset, bits | reset, 0, reset)
}

/// Every register that is stored. Write-only ports are not here: they act on others, and reading
/// one gives another port ([`read_from`]).
const SPECS: &[Spec] = &[
    ro(W_ID, 0, 0x1440),
    rw(W_MODE_RST, 0x9FFF, 0),
    rw(0x006, 0x007F, 0),
    rw(W_TXSTATCNT, 0xFFFF, 0),
    rw(0x00A, 0xFFFF, 0),
    ro(W_IF, 0xFBFF, 0),
    rw(W_IE, 0xFFFF, 0),
    rw(W_MACADDR, 0xFFFF, 0),
    rw(0x01A, 0xFFFF, 0),
    rw(0x01C, 0xFFFF, 0),
    rw(W_BSSID, 0xFFFF, 0),
    rw(0x022, 0xFFFF, 0),
    rw(0x024, 0xFFFF, 0),
    rw(0x028, 0x000F, 0),
    rw(0x02A, 0x07FF, 0),
    rw(W_TX_RETRYLIMIT, 0xFFFF, 0x0707),
    rw(0x02E, 0x0001, 0),
    rw(W_RXCNT, 0xFF0E, 0),
    rw(0x032, 0xFFFF, 0),
    ro(0x034, 0x0003, 0),
    rw(W_POWER_US, 0x0003, 0x0001),
    rw(W_POWER_TX, 0x0007, 0x0003),
    (W_POWERSTATE, 0x0303, 0x0003, 0x0200),
    rw(W_POWERFORCE, 0x8001, 0),
    ro(W_RANDOM, 0x07FF, 0x0001),
    rw(0x048, 0x0003, 0),
    rw(W_RXBUF_BEGIN, 0xFFFF, 0x4000),
    rw(W_RXBUF_END, 0xFFFF, 0x4800),
    ro(W_RXBUF_WRCSR, 0x0FFF, 0),
    rw(W_RXBUF_WR_ADDR, 0x0FFF, 0),
    rw(W_RXBUF_RD_ADDR, 0x1FFE, 0),
    rw(W_RXBUF_READCSR, 0x0FFF, 0),
    rw(W_RXBUF_COUNT, 0x0FFF, 0),
    // The last halfword read through the port, which its mirrors show.
    ro(W_RXBUF_RD_DATA, 0xFFFF, 0),
    rw(W_RXBUF_GAP, 0x1FFE, 0),
    rw(W_RXBUF_GAPDISP, 0x0FFF, 0),
    rw(W_TXBUF_WR_ADDR, 0x1FFE, 0),
    rw(W_TXBUF_COUNT, 0x0FFF, 0),
    rw(W_TXBUF_GAP, 0x1FFE, 0),
    rw(W_TXBUF_GAPDISP, 0x0FFF, 0),
    rw(W_TXBUF_BEACON, 0xFFFF, 0),
    rw(W_TXBUF_TIM, 0x00FF, 0),
    rw(W_LISTENCOUNT, 0x00FF, 0),
    rw(W_BEACONINT, 0x03FF, 0x0064),
    rw(W_LISTENINT, 0x00FF, 0),
    rw(W_TXBUF_CMD, 0xFFFF, 0),
    rw(W_TXBUF_REPLY1, 0xFFFF, 0),
    ro(W_TXBUF_REPLY2, 0xFFFF, 0),
    rw(0x09C, 0xFFFF, 0x0050),
    rw(W_TXBUF_LOC1, 0xFFFF, 0),
    rw(W_TXBUF_LOC2, 0xFFFF, 0),
    rw(W_TXBUF_LOC3, 0xFFFF, 0),
    ro(W_TXREQ_READ, 0x001F, 0x0010),
    // Read from what the transmitter does; nothing is stored.
    ro(W_TXBUSY, 0, 0),
    ro(W_TXSTAT, 0x3F03, 0),
    ro(0x0BA, 0, 0),
    rw(W_PREAMBLE, 0x0003, 0x0001),
    rw(0x0C0, 0xFFFF, 0),
    rw(0x0C4, 0xFFFF, 0),
    ro(0x0C8, 0, 0),
    rw(W_RXFILTER, 0x1FFF, 0x0401),
    rw(0x0D4, 0x0003, 0x0001),
    rw(0x0D8, 0x0FFF, 0x0004),
    rw(W_RX_LEN_CROP, 0xFFFF, 0x0602),
    rw(0x0E0, 0x000F, 0x0008),
    rw(W_US_COUNTCNT, 0x0001, 0),
    rw(W_US_COMPARECNT, 0x0001, 0),
    rw(0x0EC, 0x3F1F, 0x3F03),
    rw(0x0EE, 0x0001, 0x0001),
    rw(W_US_COMPARE, 0xFC00, 0xFC00),
    rw(0x0F2, 0xFFFF, 0xFFFF),
    rw(0x0F4, 0xFFFF, 0xFFFF),
    rw(0x0F6, 0xFFFF, 0xFFFF),
    rw(W_US_COUNT, 0xFFFF, 0),
    rw(0x0FA, 0xFFFF, 0),
    rw(0x0FC, 0xFFFF, 0),
    rw(0x0FE, 0xFFFF, 0),
    ro(0x100, 0, 0),
    ro(0x102, 0, 0),
    ro(0x104, 0, 0),
    ro(0x106, 0, 0),
    rw(W_CONTENTFREE, 0xFFFF, 0),
    rw(W_PRE_BEACON, 0xFFFF, 0),
    rw(0x118, 0xFFFF, 0),
    rw(W_BEACON_COUNT, 0xFFFF, 0),
    rw(0x120, 0x81FF, 0x0048),
    rw(0x122, 0xFFFF, 0x4840),
    rw(0x124, 0xFFFF, 0),
    ro(0x126, 0, 0x0080),
    rw(0x128, 0xFFFF, 0),
    ro(0x12A, 0, 0x1000),
    rw(0x130, 0x0FFF, 0x0142),
    rw(0x132, 0x8FFF, 0x8064),
    rw(W_POST_BEACON, 0xFFFF, 0xFFFF),
    rw(0x140, 0xFFFF, 0),
    rw(0x142, 0xFFFF, 0x2443),
    rw(0x144, 0x00FF, 0x0042),
    rw(0x146, 0x00FF, 0x0016),
    rw(0x148, 0x00FF, 0x0016),
    rw(0x14A, 0x00FF, 0x0016),
    rw(0x14C, 0xFFFF, 0x162C),
    rw(0x150, 0xFF3F, 0x0204),
    rw(0x154, 0x7A7F, 0x0058),
    ro(W_BB_READ, 0x00FF, 0x00B5),
    ro(0x15E, 0, 0),
    rw(0x160, 0x4100, 0x0100),
    rw(W_BB_POWER, 0x800F, 0x800D),
    ro(0x16A, 0, 0x0001),
    ro(0x170, 0, 0),
    ro(0x172, 0, 0),
    ro(0x174, 0, 0),
    ro(0x176, 0, 0),
    rw(W_RF_DATA2, 0xFFFF, 0x0800),
    rw(W_RF_DATA1, 0xFFFF, 0xC008),
    ro(0x180, 0, 0),
    rw(0x184, 0x413F, 0x0018),
    rw(0x190, 0xFFFF, 0),
    rw(W_TX_HDR_CNT, 0x0007, 0),
    rw(0x198, 0x000F, 0),
    ro(W_RF_PINS, 0x00C7, 0x0004),
    rw(0x1A0, 0x0933, 0),
    rw(0x1A2, 0x0003, 0x0001),
    rw(0x1A4, 0xFFFF, 0),
    ro(W_RXSTAT_INC_IF, 0x1FFF, 0),
    rw(W_RXSTAT_INC_IE, 0xFFFF, 0),
    // Read as bit 7 of each counter; nothing is stored.
    ro(W_RXSTAT_OVF_IF, 0, 0),
    rw(W_RXSTAT_OVF_IE, 0xFFFF, 0),
    rw(W_RXSTAT, 0x00FF, 0),
    rw(0x1B2, 0xFFFF, 0),
    (0x1B4, 0xFFFF, 0x00FF, 0),
    rw(0x1B6, 0xFFFF, 0),
    rw(0x1B8, 0x00FF, 0),
    rw(0x1BA, 0x00FF, 0),
    rw(0x1BC, 0xFFFF, 0),
    rw(W_RXSTAT_LAST, 0xFFFF, 0),
    rw(W_TX_ERR_COUNT, 0x00FF, 0),
    ro(W_RX_COUNT, 0xFFFF, 0),
    rw(W_CMD_STAT, 0xFF00, 0),
    rw(0x1D2, 0xFFFF, 0),
    rw(0x1D4, 0xFFFF, 0),
    rw(0x1D6, 0xFFFF, 0),
    rw(0x1D8, 0xFFFF, 0),
    rw(0x1DA, 0xFFFF, 0),
    rw(0x1DC, 0xFFFF, 0),
    rw(W_CMD_STAT_LAST, 0xFFFF, 0),
    rw(0x1F0, 0x0003, 0),
    ro(0x204, 0, 0),
    ro(0x208, 0, 0),
    ro(W_TX_SEQNO, 0x0FFF, 0),
    ro(W_RF_STATUS, 0x000F, 0x0009),
    rw(W_RAM_DISABLE, 0xFFFF, 0),
    rw(0x224, 0x0003, 0x0003),
    rw(0x230, 0x00FF, 0x0047),
    rw(0x234, 0x0EFF, 0x0EFF),
    rw(0x238, 0xFFFF, 0),
    ro(0x23C, 0, 0),
    rw(0x244, 0xFFFF, 0),
    rw(0x248, 0xFFFF, 0),
    ro(0x24C, 0, 0),
    ro(0x24E, 0, 0),
    ro(0x250, 0, 0),
    ro(0x258, 0, 0),
    ro(0x25C, 0, 0),
    ro(0x260, 0, 0x0FEF),
    ro(0x264, 0, 0),
    ro(0x268, 0, 0x0005),
    ro(0x270, 0, 0),
    ro(0x274, 0, 0x0001),
    rw(0x278, 0xFFFF, 0x000F),
    ro(0x27C, 0, 0x000A),
    rw(0x2A0, 0xFFFF, 0),
    ro(0x2A2, 0, 0x7FFF),
    ro(0x2A4, 0, 0),
    ro(0x2AC, 0, 0x0038),
    rw(0x2B4, 0x0103, 0),
    ro(0x2B8, 0, 0),
    rw(0x2C0, 0x0001, 0),
    ro(0x2C4, 0, 0x000A),
    ro(0x2C8, 0, 0),
    ro(0x2CC, 0, 0),
    rw(0x2F0, 0xFFFF, 0),
    rw(0x2F2, 0xFFFF, 0),
    rw(0x2F4, 0xFFFF, 0),
    rw(0x2F6, 0xFFFF, 0),
];

/// What the table says of one halfword of the window.
#[derive(Clone, Copy, Debug)]
pub(super) struct Register {
    /// Whether a register is there.
    pub(super) exists: bool,
    /// The bits that can be set.
    pub(super) bits: u16,
    /// The bits a program can write.
    pub(super) writable: u16,
    /// The value at power-on.
    pub(super) reset: u16,
}

/// The table by halfword, built at compile time.
static TABLE: [Register; REGISTERS] = {
    let mut table = [Register {
        exists: false,
        bits: 0,
        writable: 0,
        reset: 0,
    }; REGISTERS];
    let mut i = 0;
    while i < SPECS.len() {
        let (offset, bits, writable, reset) = SPECS[i];
        table[offset as usize / 2] = Register {
            exists: true,
            bits,
            writable,
            reset,
        };
        i += 1;
    }
    table
};

/// The register at `offset`, or `None` when nothing is there.
pub(super) fn register(offset: u16) -> Option<Register> {
    TABLE
        .get(usize::from(offset / 2))
        .copied()
        .filter(|register| register.exists)
}

/// Every register's value at power-on, by halfword.
pub(super) fn power_on() -> Vec<u16> {
    TABLE.iter().map(|register| register.reset).collect()
}

/// Whether `values` could be the registers of a running block: all of them, holding only bits that
/// exist.
pub(super) fn well_formed(values: &[u16]) -> bool {
    values.len() == REGISTERS
        && values
            .iter()
            .zip(&TABLE)
            .all(|(value, register)| value & !register.bits == 0)
}

/// The registers bit 14 of W_MODE_RST puts back to their power-on values (`wireless.md`, "Resets in
/// W_MODE_RST").
pub(super) const RESET_BY_BIT_14: [u16; 26] = [
    0x006, 0x008, 0x00A, 0x018, 0x01A, 0x01C, 0x020, 0x022, 0x024, 0x028, 0x02A, 0x02C, 0x02E,
    0x050, 0x052, 0x084, 0x0BC, 0x0D0, 0x0D4, 0x0E0, 0x0EC, 0x194, 0x198, 0x1A2, 0x224, 0x230,
];
/// The registers bit 13 puts back.
pub(super) const RESET_BY_BIT_13: [u16; 5] = [0x056, 0x0C0, 0x0C4, 0x1A4, 0x278];

/// The port a read of `offset` answers from: a write-only register shows another one, or 0 (`None`).
pub(super) const fn read_from(offset: u16) -> Option<u16> {
    Some(match offset {
        W_TXBUF_WR_DATA => W_RXBUF_RD_DATA,
        0x078 => W_TXBUF_WR_ADDR,
        W_TXREQ_RESET | W_TXREQ_SET | 0x20C => 0x09C,
        W_TXBUF_RESET => W_TXBUSY,
        W_BB_CNT => W_BB_READ,
        0x178 => W_RF_DATA2,
        W_IF_SET => W_IF,
        0x298 | 0x2B0 => W_TXBUF_TIM,
        0x2A8 => 0x238,
        W_BB_WRITE | 0x228 => return None,
        _ => offset,
    })
}
