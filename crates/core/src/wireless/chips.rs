// SPDX-License-Identifier: Apache-2.0
//! The two chips behind the block's serial ports, the baseband and the RF chip
//! (`docs/hw/wireless.md`, "Baseband and RF chips"). They hold what software puts in them; the
//! model's radio does not depend on it.

use super::Wireless;
use super::registers::{
    W_BB_CNT, W_BB_POWER, W_BB_READ, W_BB_WRITE, W_POWER_US, W_RF_DATA1, W_RF_DATA2,
};
use serde::{Deserialize, Serialize};

/// Registers of the baseband chip that a program can reach.
const BASEBAND_REGISTERS: usize = 0x69;
/// Registers of the RF chip: its number is five bits.
const RF_REGISTERS: usize = 32;
/// An RF register's data is 18 bits.
const RF_DATA_MASK: u32 = 0x3_FFFF;

/// W_BB_CNT bits 12-15: write the byte in W_BB_WRITE.
const BASEBAND_WRITE: u16 = 5;
/// W_BB_CNT bits 12-15: read a byte into W_BB_READ.
const BASEBAND_READ: u16 = 6;
/// W_BB_POWER bit 15: the port is off.
const BASEBAND_OFF: u16 = 1 << 15;
/// W_POWER_US bit 0: the 22 MHz clock is off, and the baseband port with it.
const CLOCK_OFF: u16 = 1 << 0;
/// W_RF_DATA2 bit 7: read the register.
const RF_READ: u16 = 1 << 7;

/// What the two chips hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Chips {
    /// The byte W_BB_WRITE holds for the next transfer; the port itself cannot be read.
    write: u8,
    pub(super) baseband: Vec<u8>,
    pub(super) rf: [u32; RF_REGISTERS],
}

impl Chips {
    // TODO(hw-unverified): what the registers hold at power-on (`wireless.md`, "Unverified").
    pub(super) fn new() -> Self {
        Self {
            write: 0,
            baseband: vec![0; BASEBAND_REGISTERS],
            rf: [0; RF_REGISTERS],
        }
    }

    pub(super) fn well_formed(&self) -> bool {
        self.baseband.len() == BASEBAND_REGISTERS
            && self.rf.iter().all(|value| value & !RF_DATA_MASK == 0)
    }

    /// What register `index` of the baseband chip reads.
    fn baseband(&self, index: u8) -> u8 {
        match index {
            0x00 => 0x6D,
            0x5D => 0x01,
            0x64 => 0xFF,
            _ => self.baseband.get(usize::from(index)).copied().unwrap_or(0),
        }
    }

    fn set_baseband(&mut self, index: u8, value: u8) {
        if holds_what_is_written(index)
            && let Some(register) = self.baseband.get_mut(usize::from(index))
        {
            *register = value;
        }
    }
}

/// Whether register `index` of the baseband chip can be written.
const fn holds_what_is_written(index: u8) -> bool {
    matches!(
        index,
        0x01..=0x0C | 0x13..=0x15 | 0x1B..=0x26 | 0x28..=0x4C | 0x4E..=0x5C
            | 0x62 | 0x63 | 0x65 | 0x67 | 0x68
    )
}

impl Wireless {
    /// A write to one of the chips' ports that is more than storing the value: a transfer.
    // TODO(hw-unverified): a transfer takes no time (`wireless.md`, "Unverified").
    pub(super) fn write_chip_port(&mut self, offset: u16, value: u16) {
        match offset {
            W_BB_WRITE => self.chips.write = value as u8,
            W_BB_CNT => self.baseband_transfer(value),
            W_RF_DATA2 => self.rf_transfer(value),
            _ => {}
        }
    }

    fn baseband_transfer(&mut self, control: u16) {
        if self.get(W_BB_POWER) & BASEBAND_OFF != 0 || self.get(W_POWER_US) & CLOCK_OFF != 0 {
            return;
        }
        let index = control as u8;
        match control >> 12 {
            BASEBAND_WRITE => self.chips.set_baseband(index, self.chips.write),
            BASEBAND_READ => self.set(W_BB_READ, u16::from(self.chips.baseband(index))),
            _ => {}
        }
    }

    fn rf_transfer(&mut self, control: u16) {
        let index = usize::from(control >> 2) % RF_REGISTERS;
        if control & RF_READ != 0 {
            let value = self.chips.rf[index];
            self.set(W_RF_DATA1, value as u16);
            self.set(W_RF_DATA2, (control & !0b11) | (value >> 16) as u16);
        } else {
            self.chips.rf[index] =
                (u32::from(control & 0b11) << 16) | u32::from(self.get(W_RF_DATA1));
        }
    }
}
