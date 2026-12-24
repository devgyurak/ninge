// SPDX-License-Identifier: Apache-2.0
//! The radio's power, and the resets in W_MODE_RST (`docs/hw/wireless.md`, "Power" and "Resets in
//! W_MODE_RST").

use super::Wireless;
use super::registers::{
    RESET_BY_BIT_13, RESET_BY_BIT_14, W_MODE_RST, W_POWER_US, W_POWERFORCE, W_POWERSTATE,
    W_RF_PINS, W_RF_STATUS, W_TXREQ_READ, register,
};

/// W_MODE_RST bit 0: the transmitter's master enable.
pub(super) const MODE_ON: u16 = 1 << 0;
/// W_MODE_RST bits 13 and 14: put two sets of registers back.
const RESET_13: u16 = 1 << 13;
const RESET_14: u16 = 1 << 14;
/// W_POWER_US bit 0: the 22 MHz clock is off.
pub(super) const CLOCK_OFF: u16 = 1 << 0;
/// W_POWERSTATE bit 1: ask for power.
const POWER_REQUEST: u16 = 1 << 1;
/// W_POWERSTATE bit 9: the radio is off.
const POWER_OFF: u16 = 1 << 9;
/// W_POWERFORCE bits 0 and 15: the new state, and apply it.
const FORCE_OFF: u16 = 1 << 0;
const FORCE: u16 = 1 << 15;
/// W_IF bit 11: the radio has power.
const IRQ_POWERED: u16 = 1 << 11;
/// W_RF_STATUS and W_RF_PINS of a radio that does nothing.
const RF_IDLE: u16 = 9;
const PINS_IDLE: u16 = 0x0046;
/// And of one that waits for a frame to arrive.
const RF_LISTENING: u16 = 1;
const PINS_LISTENING: u16 = 0x0084;
/// The bit of W_TXREQ_READ that is always set, which going to sleep after a beacon leaves alone.
const TXREQ_FIXED: u16 = 1 << 4;

impl Wireless {
    /// Whether the radio can send and receive.
    pub fn radio_on(&self) -> bool {
        self.get(W_POWERSTATE) & POWER_OFF == 0
    }

    /// `written` went to W_MODE_RST, which held `before`. The reset bits are not kept.
    pub(super) fn mode_written(&mut self, before: u16, written: u16) {
        if written & !before & MODE_ON != 0 {
            self.set_idle();
        }
        if written & RESET_13 != 0 {
            self.put_back(&RESET_BY_BIT_13);
        }
        if written & RESET_14 != 0 {
            self.put_back(&RESET_BY_BIT_14);
            self.transmitter.set_short_preamble(false);
        }
        self.update_power();
    }

    fn put_back(&mut self, offsets: &[u16]) {
        for &offset in offsets {
            if let Some(register) = register(offset) {
                self.set(offset, register.reset);
            }
        }
    }

    fn set_idle(&mut self) {
        self.set(W_RF_PINS, PINS_IDLE);
        self.set(W_RF_STATUS, RF_IDLE);
    }

    /// Gives the radio power if a request waits for it and the clock and the transmitter are on.
    // TODO(hw-unverified): at once; GBATEK calls the change queued (`wireless.md`, "Unverified").
    pub(super) fn update_power(&mut self) {
        let state = self.get(W_POWERSTATE);
        let ready = self.get(W_POWER_US) & CLOCK_OFF == 0 && self.get(W_MODE_RST) & MODE_ON != 0;
        if state & POWER_REQUEST != 0 && state & POWER_OFF != 0 && ready {
            self.wake();
            self.raise(IRQ_POWERED);
        }
    }

    /// W_POWERFORCE was written.
    // TODO(hw-unverified): 8000h turns the radio on at once and with no interrupt (`wireless.md`,
    // "Unverified").
    pub(super) fn force_written(&mut self) {
        match self.get(W_POWERFORCE) & (FORCE | FORCE_OFF) {
            FORCE => self.wake(),
            value if value & FORCE != 0 => self.power_off(),
            _ => {}
        }
    }

    /// The radio goes to sleep after a beacon: off as W_POWERFORCE turns it off, but for the fixed
    /// bit of W_TXREQ_READ.
    pub(super) fn sleep(&mut self) {
        let fixed = self.get(W_TXREQ_READ) & TXREQ_FIXED;
        self.power_off();
        self.set(W_TXREQ_READ, fixed);
    }

    /// The radio has power and waits for frames.
    pub(super) fn wake(&mut self) {
        self.set(W_POWERSTATE, self.get(W_POWERSTATE) & !POWER_OFF);
        self.listen();
    }

    /// The radio is not busy any more, or not yet.
    pub(super) fn listen(&mut self) {
        self.set(W_RF_PINS, PINS_LISTENING);
        self.set(W_RF_STATUS, RF_LISTENING);
    }

    /// The radio goes off at once. A request for power that was granted is over with it, so it takes
    /// a new write of W_POWERSTATE to turn the radio on again.
    // TODO(hw-unverified): that the request ends (`wireless.md`, "Unverified").
    pub(super) fn power_off(&mut self) {
        self.set(
            W_POWERSTATE,
            (self.get(W_POWERSTATE) | POWER_OFF) & !POWER_REQUEST,
        );
        self.set(W_TXREQ_READ, 0);
        self.transmitter.stop();
        if let Some(until) = self.receiver.due() {
            self.receiver.stop();
            // The access point does not know. It finds out when its frame is over.
            self.air_free(until);
        }
        self.set_idle();
    }
}
