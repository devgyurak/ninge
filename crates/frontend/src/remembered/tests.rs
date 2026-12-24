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
