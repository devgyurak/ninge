// SPDX-License-Identifier: Apache-2.0
//! The register windows into the RAM, and the transmit slots' requests.

use super::*;

/// The halfwords `count` reads of W_RXBUF_RD_DATA give, and the read address after them.
fn window_reads(w: &mut Wireless, count: usize) -> (Vec<u16>, u16) {
    let values = (0..count).map(|_| read(w, W_RXBUF_RD_DATA)).collect();
    (values, read(w, W_RXBUF_RD_ADDR))
}

/// A block whose RAM holds, in every halfword, its own byte offset.
fn numbered() -> Wireless {
    let mut w = Wireless::new();
    (0..0x2000).step_by(2).for_each(|at| w.set_ram_half(at, at));
    w
}

#[test]
fn given_a_ring_when_the_window_reads_to_its_end_then_it_goes_on_at_the_beginning() {
    let mut w = numbered();
    write(&mut w, W_RXBUF_BEGIN, 0x4C00);
    write(&mut w, W_RXBUF_END, 0x5F60);
    write(&mut w, W_RXBUF_RD_ADDR, 0x1F5C);
    assert_eq!(
        window_reads(&mut w, 3),
        (vec![0x1F5C, 0x1F5E, 0x0C00], 0x0C02)
    );
}

#[test]
fn given_a_gap_when_the_window_reads_up_to_it_then_it_jumps_over_it() {
    let mut w = numbered();
    write(&mut w, W_RXBUF_GAP, 0x0104);
    write(&mut w, W_RXBUF_GAPDISP, 8);
    write(&mut w, W_RXBUF_RD_ADDR, 0x0100);
    assert_eq!(window_reads(&mut w, 3).0, [0x0100, 0x0102, 0x0114]);
}

#[test]
fn given_a_gap_that_runs_past_the_end_when_the_window_jumps_then_it_wraps_into_the_ring() {
    let mut w = numbered();
    write(&mut w, W_RXBUF_BEGIN, 0x4400);
    write(&mut w, W_RXBUF_GAP, 0x07FC);
    write(&mut w, W_RXBUF_GAPDISP, 4);
    write(&mut w, W_RXBUF_RD_ADDR, 0x07FA);
    // 7FCh + 8 is 4 past the end (800h), so the ring's fifth byte.
    assert_eq!(window_reads(&mut w, 2).0, [0x07FA, 0x0404]);
}

#[test]
fn given_a_mirror_of_the_window_when_it_is_read_then_it_shows_the_last_halfword_and_stays() {
    let mut w = numbered();
    write(&mut w, W_RXBUF_RD_ADDR, 0x0010);
    let first = read(&mut w, W_RXBUF_RD_DATA);
    let mirrors = [0x9060, 0x8070].map(|offset| read_at(&mut w, offset, Width::Half, 0));
    let peeked = Device::<false>::peek(&w, 0x8060, Width::Half, cx_at(0));
    assert_eq!(
        (first, mirrors, peeked, read(&mut w, W_RXBUF_RD_ADDR)),
        (0x10, [0x10; 2], 0x10, 0x12)
    );
}

#[test]
fn given_the_write_window_when_it_reaches_the_gap_then_it_jumps_over_it() {
    let mut w = Wireless::new();
    write(&mut w, W_TXBUF_GAP, 0x0004);
    write(&mut w, W_TXBUF_GAPDISP, 2);
    write(&mut w, W_TXBUF_WR_DATA, 0x1111);
    write(&mut w, W_TXBUF_WR_DATA, 0x2222);
    write(&mut w, W_TXBUF_WR_DATA, 0x3333);
    let seen = [0, 2, 4, 6, 8].map(|at| w.ram_half(at));
    assert_eq!(seen, [0x1111, 0x2222, 0, 0, 0x3333]);
}

#[test]
fn given_a_count_on_each_window_when_it_runs_out_then_its_flag_is_set_once() {
    let mut w = Wireless::new();
    write(&mut w, W_TXBUF_COUNT, 2);
    write(&mut w, W_RXBUF_COUNT, 1);
    write(&mut w, W_TXBUF_WR_DATA, 0);
    let one_left = read(&mut w, W_IF);
    write(&mut w, W_TXBUF_WR_DATA, 0);
    let written = read(&mut w, W_IF);
    read(&mut w, W_RXBUF_RD_DATA);
    let both = read(&mut w, W_IF);
    write(&mut w, W_IF, 0xFFFF);
    write(&mut w, W_TXBUF_WR_DATA, 0);
    let after = (read(&mut w, W_IF), read(&mut w, W_TXBUF_COUNT));
    assert_eq!((one_left, written, both, after), (0, 0x100, 0x300, (0, 0)));
}

#[test]
fn given_w_rxcnt_bit_0_when_it_is_written_then_the_write_cursor_moves_and_the_bit_reads_0() {
    let mut w = Wireless::new();
    write(&mut w, W_RXBUF_WR_ADDR, 0x0600);
    let before = read(&mut w, W_RXBUF_WRCSR);
    write(&mut w, W_RXCNT, 0x8001);
    let after = (read(&mut w, W_RXBUF_WRCSR), read(&mut w, W_RXCNT));
    assert_eq!((before, after), (0, (0x0600, 0x8000)));
}

#[test]
fn given_requests_when_some_are_reset_then_the_others_stay() {
    let mut w = Wireless::new();
    write(&mut w, W_TXREQ_SET, 0xFFFD);
    write(&mut w, W_TXREQ_RESET, 0xFFF4);
    assert_eq!(read(&mut w, W_TXREQ_READ), 0x0019);
}

#[test]
fn given_filled_slots_when_w_txbuf_reset_names_some_then_only_those_are_emptied() {
    let slots = [
        W_TXBUF_LOC1,
        W_TXBUF_CMD,
        W_TXBUF_LOC2,
        W_TXBUF_LOC3,
        W_TXBUF_REPLY1,
    ];
    let after = |named: u16| {
        let mut w = Wireless::new();
        write_each(&mut w, &slots, 0x8123);
        write(&mut w, W_TXBUF_RESET, named);
        slots.map(|slot| read(&mut w, slot) >> 15)
    };
    assert_eq!(
        [after(0x01), after(0x0C), after(0x82)],
        [[0, 1, 1, 1, 1], [1, 1, 0, 0, 1], [1, 0, 1, 1, 0]]
    );
}
