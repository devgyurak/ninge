// SPDX-License-Identifier: Apache-2.0
//! The wireless block on its own (`docs/hw/wireless.md`), reached as the bus reaches it: by offset
//! from `0480_0000h`. Expected values come from the note.

use super::registers::*;
use super::*;
use crate::io::device::{Lines, cx_at};

mod ap;
mod buffers;
mod chips;
mod clock;
mod power;
mod receive;
mod registers;
mod transmit;

/// Offset of the register block and of the RAM as programs use them.
const REGS: u32 = 0x8000;
const RAM: u32 = 0x4000;

fn write(w: &mut Wireless, register: u16, value: u16) -> Effect {
    write_at(w, REGS + u32::from(register), Width::Half, value.into(), 0)
}

fn write_each(w: &mut Wireless, registers: &[u16], value: u16) {
    for &register in registers {
        write(w, register, value);
    }
}

fn write_at(w: &mut Wireless, offset: u32, width: Width, value: u32, now: u64) -> Effect {
    Device::<false>::write(w, offset, width, value, cx_at(now))
}

fn read(w: &mut Wireless, register: u16) -> u16 {
    read_at(w, REGS + u32::from(register), Width::Half, 0) as u16
}

fn read_at(w: &mut Wireless, offset: u32, width: Width, now: u64) -> u32 {
    Device::<false>::read(w, offset, width, cx_at(now)).0
}

/// Whether an access asked for the ARM7's wireless interrupt.
fn interrupts(effect: Effect) -> bool {
    effect.requests == Requests::for_cpu::<false>(WIFI_IRQ)
}

/// The context of an access while POWCNT2 keeps the block off.
fn unpowered() -> Cx<'static> {
    let lines = Lines {
        wireless_powered: false,
        ..Lines::default()
    };
    Cx { lines, ..cx_at(0) }
}
