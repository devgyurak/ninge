// SPDX-License-Identifier: Apache-2.0
//! The command log. Expected values come from `docs/hw/gx-stub.md` ("The command set": the IDs, the
//! names and the number of parameter words) and from `log.rs`'s own contract: a command is logged
//! when it executes, a SWAP_BUFFERS that swaps the polygon sets also swaps the log's two sets, and
//! a savestate leaves the log out.

use super::*;

const MTX_MODE_ID: u32 = 0x10;
const MTX_PUSH_ID: u32 = 0x11;
const SHININESS_ID: u32 = 0x34;
const BEGIN_VTXS_ID: u32 = 0x40;
const VTX_16_ID: u32 = 0x23;
const SWAP_ID: u32 = 0x50;

fn command(gpu: &mut Gpu3d, id: u32, params: &[u32]) {
    send(gpu, &[id]);
    send(gpu, params);
}

/// A list of `(id, params)` as the log holds it.
type Logged = Vec<(u8, Vec<u32>)>;

fn collect(commands: Commands<'_>) -> Logged {
    commands
        .map(|logged| (logged.id, logged.params.to_vec()))
        .collect()
}

fn filling(gpu: &Gpu3d) -> Logged {
    collect(gpu.command_log().filling())
}

fn last_complete(gpu: &Gpu3d) -> Logged {
    collect(gpu.command_log().last_complete())
}

/// A triangle's worth of commands, so that SWAP_BUFFERS finds a finished list.
fn triangle(gpu: &mut Gpu3d) {
    command(gpu, BEGIN_VTXS_ID, &[0]);
    (0..3).for_each(|_| command(gpu, VTX_16_ID, &[0, 0]));
}

/// A list with two of a triangle's three vertices, so that SWAP_BUFFERS locks the hardware up.
fn unfinished_triangle(gpu: &mut Gpu3d) {
    command(gpu, BEGIN_VTXS_ID, &[0]);
    (0..2).for_each(|_| command(gpu, VTX_16_ID, &[0, 0]));
}

#[test]
fn given_a_command_without_parameters_when_it_executes_then_the_log_holds_it_with_none() {
    let mut gpu = Gpu3d::new();
    command(&mut gpu, MTX_PUSH_ID, &[]);
    assert_eq!(filling(&gpu), vec![(0x11, vec![])]);
}

#[test]
fn given_a_command_with_one_parameter_when_it_executes_then_the_log_holds_that_word() {
    let mut gpu = Gpu3d::new();
    command(&mut gpu, MTX_MODE_ID, &[2]);
    assert_eq!(filling(&gpu), vec![(0x10, vec![2])]);
}

#[test]
fn given_a_command_with_32_parameters_when_it_executes_then_the_log_holds_all_32_words() {
    let words: Vec<u32> = (100..132).collect();
    let mut gpu = Gpu3d::new();
    command(&mut gpu, SHININESS_ID, &words);
    assert_eq!(filling(&gpu), vec![(0x34, words)]);
}

#[test]
fn given_commands_in_one_packed_word_when_they_execute_then_the_log_keeps_their_order() {
    let mut gpu = Gpu3d::new();
    send(&mut gpu, &[pack([MTX_PUSH, MTX_MODE, MTX_PUSH, 0]), 1]);
    assert_eq!(
        filling(&gpu),
        vec![(0x11, vec![]), (0x10, vec![1]), (0x11, vec![])]
    );
}

#[test]
fn given_a_command_still_in_the_queue_when_the_log_is_read_then_it_is_not_there_yet() {
    let mut gpu = Gpu3d::new();
    gpu.write(GXFIFO, Width::Word, MTX_PUSH.into(), cx_at(0));
    assert_eq!(filling(&gpu), vec![]);
}

#[test]
fn given_a_write_to_a_rendering_register_when_it_lands_then_the_log_is_unchanged() {
    let mut gpu = Gpu3d::new();
    write(&mut gpu, RENDER_OFFSET + 0x10, Width::Word, 0x1234);
    assert_eq!(filling(&gpu), vec![]);
}

#[test]
fn given_a_frame_in_progress_when_no_swap_has_run_then_the_last_complete_list_is_empty() {
    let mut gpu = Gpu3d::new();
    triangle(&mut gpu);
    assert_eq!((filling(&gpu).len(), last_complete(&gpu)), (4, vec![]));
}

#[test]
fn given_a_swap_when_it_ends_then_the_frame_up_to_and_including_it_is_the_last_complete_list() {
    let mut gpu = Gpu3d::new();
    triangle(&mut gpu);
    command(&mut gpu, SWAP_ID, &[0]);
    assert_eq!(
        (
            last_complete(&gpu).len(),
            last_complete(&gpu).last().cloned(),
            filling(&gpu)
        ),
        (5, Some((0x50, vec![0])), vec![])
    );
}

#[test]
fn given_a_swap_when_it_is_executing_then_the_log_has_not_swapped_yet() {
    let mut gpu = Gpu3d::new();
    triangle(&mut gpu);
    gpu.write(GXFIFO, Width::Word, SWAP_ID, cx_at(0));
    gpu.write(GXFIFO, Width::Word, 0, cx_at(0));
    assert_eq!((last_complete(&gpu), filling(&gpu).len()), (vec![], 4));
}

#[test]
fn given_two_swaps_when_the_second_ends_then_the_last_complete_list_holds_only_the_second_frame() {
    let mut gpu = Gpu3d::new();
    triangle(&mut gpu);
    command(&mut gpu, SWAP_ID, &[0]);
    command(&mut gpu, MTX_MODE_ID, &[1]);
    command(&mut gpu, SWAP_ID, &[0]);
    assert_eq!(last_complete(&gpu), vec![(0x10, vec![1]), (0x50, vec![0])]);
}

#[test]
fn given_a_command_after_a_swap_when_it_executes_then_it_is_in_the_filling_list() {
    let mut gpu = Gpu3d::new();
    triangle(&mut gpu);
    command(&mut gpu, SWAP_ID, &[0]);
    command(&mut gpu, MTX_PUSH_ID, &[]);
    assert_eq!(filling(&gpu), vec![(0x11, vec![])]);
}

/// A SHININESS takes 33 words in the log (header and 32 parameters), so 1985 fill 65,505 of the
/// 65,536 and the 1986th does not fit.
const FITTING_SHININESS: usize = 1985;

fn after_shininess(count: usize) -> Gpu3d {
    let mut gpu = Gpu3d::new();
    (0..count).for_each(|_| command(&mut gpu, SHININESS_ID, &[7; 32]));
    gpu
}

#[test]
fn given_commands_that_fill_the_set_when_one_more_arrives_then_it_is_counted_and_not_kept() {
    let gpu = after_shininess(FITTING_SHININESS + 1);
    let log = gpu.command_log().filling();
    assert_eq!((log.len(), log.dropped()), (1985, 1));
}

#[test]
fn given_an_overflow_when_a_smaller_command_follows_then_it_is_dropped_too() {
    let mut gpu = after_shininess(FITTING_SHININESS + 1);
    command(&mut gpu, MTX_PUSH_ID, &[]);
    let log = gpu.command_log().filling();
    assert_eq!((log.len(), log.dropped()), (1985, 2));
}

#[test]
fn given_an_exactly_full_set_when_the_next_command_arrives_then_the_count_stays_zero_below_it() {
    let gpu = after_shininess(FITTING_SHININESS);
    assert_eq!(gpu.command_log().filling().dropped(), 0);
}

#[test]
fn given_an_overflow_when_commands_keep_coming_then_the_set_does_not_grow() {
    let before = Gpu3d::new().command_log().capacity_for_test();
    let gpu = after_shininess(FITTING_SHININESS + 20);
    assert_eq!(gpu.command_log().capacity_for_test(), before);
}

#[test]
fn given_an_overflow_when_a_swap_runs_then_the_next_frame_starts_with_no_dropped_commands() {
    let mut gpu = after_shininess(FITTING_SHININESS + 5);
    command(&mut gpu, SWAP_ID, &[0]);
    let (kept, dropped) = (
        gpu.command_log().last_complete().dropped(),
        gpu.command_log().filling().dropped(),
    );
    assert_eq!((kept, dropped), (6, 0));
}

#[test]
fn given_a_log_with_commands_when_the_gpu_is_cloned_then_the_room_is_kept() {
    let mut gpu = Gpu3d::new();
    command(&mut gpu, MTX_PUSH_ID, &[]);
    let copy = gpu.clone();
    assert_eq!(
        copy.command_log().capacity_for_test(),
        gpu.command_log().capacity_for_test()
    );
}

#[test]
fn given_a_locked_up_engine_when_more_commands_arrive_then_the_log_gains_nothing() {
    let mut gpu = Gpu3d::new();
    unfinished_triangle(&mut gpu);
    command(&mut gpu, SWAP_ID, &[0]);
    let at_lockup = filling(&gpu).len();
    command(&mut gpu, MTX_PUSH_ID, &[]);
    command(&mut gpu, MTX_MODE_ID, &[1]);
    assert_eq!(
        (gpu.locked_up(), at_lockup, filling(&gpu).len()),
        (true, 4, 4)
    );
}

#[test]
fn given_a_locked_up_engine_when_the_listed_commands_are_asked_then_they_are_the_frame_it_locked_up_in()
 {
    let mut gpu = Gpu3d::new();
    command(&mut gpu, MTX_PUSH_ID, &[]);
    command(&mut gpu, SWAP_ID, &[0]);
    unfinished_triangle(&mut gpu);
    command(&mut gpu, SWAP_ID, &[0]);
    let listed: Vec<u8> = gpu.listed_commands().map(|c| c.id).collect();
    assert_eq!(
        (gpu.locked_up(), listed),
        (true, vec![0x40, 0x23, 0x23, 0x50])
    );
}

#[test]
fn given_an_engine_that_is_not_locked_up_when_the_listed_commands_are_asked_then_they_are_the_last_complete_frame()
 {
    let mut gpu = Gpu3d::new();
    command(&mut gpu, MTX_PUSH_ID, &[]);
    command(&mut gpu, SWAP_ID, &[0]);
    command(&mut gpu, MTX_MODE_ID, &[1]);
    let listed: Vec<u8> = gpu.listed_commands().map(|c| c.id).collect();
    assert_eq!(listed, vec![0x11, 0x50]);
}

#[test]
fn given_a_state_with_a_log_when_saved_and_loaded_then_the_log_is_empty_and_the_bytes_are_the_same()
{
    let mut original = Gpu3d::new();
    triangle(&mut original);
    command(&mut original, SWAP_ID, &[0]);
    let bytes = postcard::to_allocvec(&original).unwrap();
    let restored: Gpu3d = postcard::from_bytes(&bytes).unwrap();
    let again = postcard::to_allocvec(&restored).unwrap();
    assert_eq!(
        (
            bytes == again,
            last_complete(&original).len(),
            last_complete(&restored).len()
        ),
        (true, 5, 0)
    );
}

#[test]
fn given_two_logs_that_hold_different_commands_when_compared_then_they_are_equal() {
    let mut logged = CommandLog::default();
    logged.record(0x11, &[0; MAX_PARAMS]);
    assert_eq!(logged, CommandLog::default());
}

#[test]
fn given_a_restored_state_when_commands_run_then_they_are_logged_without_growing_the_room() {
    let original = Gpu3d::new();
    let bytes = postcard::to_allocvec(&original).unwrap();
    let mut restored: Gpu3d = postcard::from_bytes(&bytes).unwrap();
    let before = restored.command_log().capacity_for_test();
    command(&mut restored, MTX_PUSH_ID, &[]);
    assert_eq!(
        (
            restored.command_log().capacity_for_test(),
            filling(&restored).len()
        ),
        (before, 1)
    );
}

fn name_failures() -> Vec<u8> {
    (0..=u8::MAX)
        .filter(|&id| command_name(id).is_some() != parameter_count(id).is_some())
        .collect()
}

#[test]
fn given_every_id_when_asked_for_a_name_then_exactly_the_ids_with_a_parameter_count_have_one() {
    assert_eq!(name_failures(), Vec::<u8>::new());
}

#[test]
fn given_ids_from_the_command_table_when_named_then_the_mnemonics_match_the_note() {
    assert_eq!(
        [0x16, 0x23, 0x50, 0x41, 0x05, 0x00].map(command_name),
        [
            Some("MTX_LOAD_4x4"),
            Some("VTX_16"),
            Some("SWAP_BUFFERS"),
            Some("END_VTXS"),
            None,
            None
        ]
    );
}
