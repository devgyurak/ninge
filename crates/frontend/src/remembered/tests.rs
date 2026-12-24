// SPDX-License-Identifier: Apache-2.0
//! Tests of `remembered`: the text form, the order of the programs, and the file.

use super::*;

fn recent(rom: &str) -> Recent {
    Recent {
        rom: PathBuf::from(rom),
        save: None,
        save_type: None,
    }
}

fn full() -> Remembered {
    Remembered {
        volume: Volume::new(65).expect("in range"),
        network: true,
        dns: Some(Ipv4Addr::new(192, 0, 2, 53)),
        network_settings: Some(PathBuf::from("/a b/network.bin")),
        focus_pause: true,
        threads_3d: Some(4),
        recent: vec![
            Recent {
                save: Some(PathBuf::from("/saves/one = 1.sav")),
                save_type: Some(SaveType::Flash512K),
                ..recent("/roms/one.nds")
            },
            recent("/roms/two .nds"),
        ],
    }
}

fn run_of(rom: &str) -> Options {
    Options {
        rom: Some(PathBuf::from(rom)),
        ..Options::default()
    }
}

/// The ROMs `all` remembers.
fn roms(all: &Remembered) -> Vec<String> {
    all.recent
        .iter()
        .map(|recent| recent.rom.display().to_string())
        .collect()
}

/// What is remembered after the programs `ran` in turn.
fn after_runs(ran: &[String]) -> Remembered {
    ran.iter().fold(Remembered::default(), |mut all, rom| {
        all.ran(&run_of(rom));
        all
    })
}

#[test]
fn given_everything_set_when_written_and_read_then_it_is_the_same() {
    assert_eq!(Remembered::parse(&full().to_text()), full());
    let none = Remembered::default();
    assert_eq!(Remembered::parse(&none.to_text()), none);
}

#[test]
fn given_lines_nobody_understands_when_read_then_the_others_still_count() {
    let text = "volume = loud\nvolume = 101\nnonsense\ncolor = red\nrecent-save = /a.sav\n\
                dns = here\n3d-threads = 0\nfocus-pause = on\n";
    assert_eq!(
        Remembered::parse(text),
        Remembered {
            focus_pause: true,
            ..Remembered::default()
        }
    );
}

#[test]
fn given_a_path_with_a_line_break_when_written_then_its_program_is_left_out() {
    let mut all = full();
    all.recent[0].rom = PathBuf::from("/roms/a\nvolume = 0");
    let read = Remembered::parse(&all.to_text());
    assert_eq!(
        (read.volume, roms(&read)),
        (all.volume, vec!["/roms/two .nds".to_string()])
    );
}

#[test]
fn given_a_program_that_ran_before_when_it_runs_again_then_it_moves_to_the_front() {
    let ran = ["/a", "/b", "/a"].map(String::from);
    assert_eq!(roms(&after_runs(&ran)), ["/a", "/b"]);
}

#[test]
fn given_many_programs_when_they_have_run_then_only_the_last_are_kept() {
    let ran: Vec<String> = (0..20).map(|n| format!("/{n}")).collect();
    let kept = roms(&after_runs(&ran));
    assert_eq!((kept.len(), kept[0].as_str()), (MAX_RECENT, "/19"));
}

#[test]
fn given_no_rom_when_a_run_is_noted_then_nothing_is_added() {
    let mut all = Remembered::default();
    all.ran(&Options::default());
    assert_eq!(all, Remembered::default());
}

#[test]
fn given_a_folder_that_is_not_there_when_stored_then_the_file_is_made_and_reads_back() {
    let folder = std::env::temp_dir().join(format!("ninge-remembered-{}", std::process::id()));
    let path = folder.join("ninge/start.conf");
    let before = Remembered::load(&path).expect("no file is fine");
    full().store(&path).expect("the temp dir is writable");
    let after = Remembered::load(&path).expect("it was written");
    let _ = std::fs::remove_dir_all(&folder);
    assert_eq!((before, after), (Remembered::default(), full()));
}

/// Runs `steps` on a file that holds [`full`], and returns what they returned and what it holds then.
fn on_a_file<R>(name: &str, steps: impl FnOnce(&Path) -> R) -> (R, Remembered) {
    let folder = std::env::temp_dir().join(format!("ninge-keeper-{name}-{}", std::process::id()));
    let path = folder.join("start.conf");
    full().store(&path).expect("the temp dir is writable");
    let returned = steps(&path);
    let held = Remembered::load(&path).expect("it was written");
    let _ = std::fs::remove_dir_all(&folder);
    (returned, held)
}

/// What another ninge writes.
fn others() -> Remembered {
    let mut others = full();
    others.ran(&run_of("/roms/others.nds"));
    others
}

#[test]
fn given_another_ninge_that_wrote_when_this_one_has_nothing_new_then_it_does_not_write_over_it() {
    let (done, held) = on_a_file("nothing-new", |path| {
        let mut keeper = Keeper::new(Some(path.to_path_buf()), full());
        others().store(path).expect("written");
        keeper.store(&full())
    });
    assert_eq!((done, held), (Ok(()), others()));
}

#[test]
fn given_another_ninge_that_wrote_when_a_run_changed_the_volume_then_only_the_volume_is_new() {
    let volume = Volume::new(5).expect("a volume");
    let louder = |all: Remembered| Remembered { volume, ..all };
    let (last, held) = on_a_file("volume", |path| {
        let mut keeper = Keeper::new(Some(path.to_path_buf()), full());
        others().store(path).expect("written");
        keeper.store_volume(volume).expect("written");
        // What the screen says after that run is nothing new either.
        keeper.store(&louder(full())).expect("nothing to write");
        keeper.last().clone()
    });
    assert_eq!((last, held), (louder(full()), louder(others())));
}

#[test]
fn given_something_new_when_it_is_stored_then_the_file_has_it() {
    let (done, held) = on_a_file("new", |path| {
        Keeper::new(Some(path.to_path_buf()), full()).store(&others())
    });
    assert_eq!((done, held), (Ok(()), others()));
}

#[test]
fn given_a_file_that_cannot_be_written_when_stored_then_it_says_so_and_tries_again_the_next_time() {
    // A folder is where the file should be.
    let mut keeper = Keeper::new(Some(std::env::temp_dir()), full());
    let failed = [(); 2].map(|()| keeper.store(&others()).is_err());
    let volume = keeper.store_volume(Volume::FULL).is_err();
    assert_eq!((failed, volume), ([true; 2], true));
}

#[test]
fn given_no_file_when_something_is_stored_then_nothing_fails() {
    let mut keeper = Keeper::new(None, full());
    let done = (keeper.store(&others()), keeper.store_volume(Volume::FULL));
    assert_eq!(done, (Ok(()), Ok(())));
}
