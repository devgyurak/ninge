// SPDX-License-Identifier: Apache-2.0
//! Tests of `cli`.

use super::*;

fn parse(args: &[&str]) -> Result<Options, UsageError> {
    parse_args(args.iter().map(OsString::from))
}

fn rom_only(path: &str) -> Options {
    Options {
        rom: Some(PathBuf::from(path)),
        ..Options::default()
    }
}

#[test]
fn given_no_arguments_when_parsing_then_there_is_no_rom() {
    assert_eq!(parse(&[]), Ok(Options::default()));
}

#[test]
fn given_one_path_when_parsing_then_it_is_the_rom() {
    assert_eq!(parse(&["a.nds"]), Ok(rom_only("a.nds")));
}

#[test]
fn given_two_paths_when_parsing_then_it_is_a_usage_error() {
    let message = parse(&["a.nds", "b.nds"]).unwrap_err().to_string();
    assert_eq!(message, format!("expected at most one ROM path\n{USAGE}"));
}

#[test]
fn given_an_option_when_parsing_then_it_is_a_usage_error() {
    let message = parse(&["-x"]).unwrap_err().to_string();
    assert_eq!(message, format!("unknown option -x\n{USAGE}"));
}

#[test]
fn given_save_flags_when_parsing_then_the_options_carry_the_path_and_the_type() {
    assert_eq!(
        parse(&["a.nds", "--save", "s.bin", "--save-type", "flash-512k"]),
        Ok(Options {
            rom: Some(PathBuf::from("a.nds")),
            save: Some(PathBuf::from("s.bin")),
            save_type: Some(SaveType::Flash512K),
            record: None,
            no_audio: false,
            focus_pause: false,
            threads_3d: None,
            ..Options::default()
        })
    );
}

#[test]
fn given_the_flags_before_the_rom_when_parsing_then_the_rom_is_still_found() {
    assert_eq!(
        parse(&["--save-type", "none", "a.nds"]),
        Ok(Options {
            rom: Some(PathBuf::from("a.nds")),
            save: None,
            save_type: Some(SaveType::None),
            record: None,
            no_audio: false,
            focus_pause: false,
            threads_3d: None,
            ..Options::default()
        })
    );
}

#[test]
fn given_a_save_flag_without_a_value_when_parsing_then_it_is_a_usage_error() {
    let message = parse(&["a.nds", "--save"]).unwrap_err().to_string();
    assert_eq!(message, format!("--save needs a path\n{USAGE}"));
}

#[test]
fn given_a_save_type_flag_without_a_value_when_parsing_then_it_is_a_usage_error() {
    let message = parse(&["a.nds", "--save-type"]).unwrap_err().to_string();
    assert_eq!(message, format!("--save-type needs a name\n{USAGE}"));
}

#[test]
fn given_an_unknown_save_type_when_parsing_then_the_error_lists_the_types() {
    let message = parse(&["a.nds", "--save-type", "flash-3m"])
        .unwrap_err()
        .to_string();
    assert!(message.contains("flash-3m") && message.contains("eeprom-8k"));
}

#[test]
fn given_a_save_flag_and_no_rom_when_parsing_then_it_is_a_usage_error() {
    let message = parse(&["--save", "s.bin"]).unwrap_err().to_string();
    assert_eq!(
        message,
        format!("--save and --save-type need a ROM\n{USAGE}")
    );
}

#[test]
fn given_a_repeated_save_flag_when_parsing_then_it_is_a_usage_error() {
    let message = parse(&["a.nds", "--save", "x", "--save", "y"])
        .unwrap_err()
        .to_string();
    assert_eq!(message, format!("unknown option --save\n{USAGE}"));
}

#[test]
fn given_no_audio_alone_when_parsing_then_it_is_set_and_there_is_no_rom() {
    assert_eq!(
        parse(&["--no-audio"]),
        Ok(Options {
            no_audio: true,
            ..Options::default()
        })
    );
}

#[test]
fn given_no_audio_with_a_rom_and_save_flags_when_parsing_then_all_of_them_are_kept() {
    assert_eq!(
        parse(&["a.nds", "--save", "s.bin", "--no-audio"]),
        Ok(Options {
            rom: Some(PathBuf::from("a.nds")),
            save: Some(PathBuf::from("s.bin")),
            no_audio: true,
            ..Options::default()
        })
    );
}

#[test]
fn given_no_audio_twice_when_parsing_then_it_is_a_usage_error() {
    let message = parse(&["--no-audio", "--no-audio"])
        .unwrap_err()
        .to_string();
    assert_eq!(message, format!("unknown option --no-audio\n{USAGE}"));
}

#[test]
fn given_no_arguments_when_parsing_then_audio_is_on() {
    assert!(!parse(&[]).unwrap().no_audio);
}

#[test]
fn given_no_arguments_when_parsing_then_the_run_does_not_pause_without_focus() {
    assert!(!parse(&[]).unwrap().focus_pause);
}

#[test]
fn given_focus_pause_alone_when_parsing_then_it_is_set_and_there_is_no_rom() {
    assert_eq!(
        parse(&["--focus-pause"]),
        Ok(Options {
            focus_pause: true,
            ..Options::default()
        })
    );
}

#[test]
fn given_focus_pause_after_a_rom_and_no_audio_when_parsing_then_all_of_them_are_kept() {
    assert_eq!(
        parse(&["--no-audio", "a.nds", "--focus-pause"]),
        Ok(Options {
            rom: Some(PathBuf::from("a.nds")),
            no_audio: true,
            focus_pause: true,
            ..Options::default()
        })
    );
}

#[test]
fn given_focus_pause_twice_when_parsing_then_it_is_a_usage_error() {
    let message = parse(&["--focus-pause", "--focus-pause"])
        .unwrap_err()
        .to_string();
    assert_eq!(message, format!("unknown option --focus-pause\n{USAGE}"));
}

#[test]
fn given_record_and_a_path_when_parsing_then_the_options_carry_it() {
    assert_eq!(
        parse(&["a.nds", "--record", "run.ninput"]),
        Ok(Options {
            record: Some(PathBuf::from("run.ninput")),
            ..rom_only("a.nds")
        })
    );
}

#[test]
fn given_a_bad_record_flag_when_parsing_then_each_case_is_a_usage_error() {
    let cases: [&[&str]; 3] = [
        &["a.nds", "--record"],
        &["a.nds", "--record", "a", "--record", "b"],
        &["--record", "run.ninput"],
    ];
    let failures: Vec<_> = cases.iter().filter(|case| parse(case).is_ok()).collect();
    assert_eq!(failures, Vec::<&&[&str]>::new());
}

#[test]
fn given_record_without_a_rom_when_parsing_then_the_message_says_it_needs_one() {
    let message = parse(&["--record", "run.ninput"]).unwrap_err().to_string();
    assert_eq!(message, format!("--record needs a ROM\n{USAGE}"));
}

/// The result of parsing `--3d-threads` with `value`, as the thread count or the whole error.
fn threads_of(value: &str) -> Result<Option<usize>, String> {
    parse(&["--3d-threads", value])
        .map(|options| options.threads_3d)
        .map_err(|error| error.to_string())
}

#[test]
fn given_one_thread_when_parsing_then_the_count_is_one() {
    assert_eq!(threads_of("1"), Ok(Some(1)));
}

#[test]
fn given_a_thread_count_when_parsing_then_the_options_carry_it() {
    assert_eq!(threads_of("6"), Ok(Some(6)));
}

#[test]
fn given_no_thread_option_when_parsing_then_the_count_is_left_to_the_host() {
    assert_eq!(parse(&["a.nds"]).map(|o| o.threads_3d), Ok(None));
}

/// The values `--3d-threads` refuses, with the error each gets.
fn refused_thread_counts() -> Vec<(&'static str, String)> {
    ["0", "-1", "two", "", "1.5", "65", "100000"]
        .iter()
        .filter_map(|&value| threads_of(value).err().map(|error| (value, error)))
        .collect()
}

#[test]
fn given_zero_a_negative_a_non_number_or_too_many_when_parsing_then_each_is_a_usage_error() {
    let refused: Vec<&str> = refused_thread_counts().iter().map(|(v, _)| *v).collect();
    assert_eq!(refused, vec!["0", "-1", "two", "", "1.5", "65", "100000"]);
}

#[test]
fn given_the_largest_allowed_count_when_parsing_then_it_is_kept() {
    assert_eq!(threads_of("64"), Ok(Some(MAX_3D_THREADS)));
}

#[test]
fn given_zero_threads_when_parsing_then_the_error_names_the_minimum() {
    assert_eq!(
        threads_of("0"),
        Err(format!(
            "--3d-threads needs a whole number from 1 to 64, not 0\n{USAGE}"
        ))
    );
}

#[test]
fn given_the_thread_flag_without_a_value_when_parsing_then_it_is_a_usage_error() {
    let message = parse(&["--3d-threads"]).unwrap_err().to_string();
    assert_eq!(message, format!("--3d-threads needs a number\n{USAGE}"));
}

#[test]
fn given_the_thread_flag_twice_when_parsing_then_it_is_a_usage_error() {
    let message = parse(&["--3d-threads", "2", "--3d-threads", "3"])
        .unwrap_err()
        .to_string();
    assert_eq!(message, format!("unknown option --3d-threads\n{USAGE}"));
}

#[test]
fn given_the_thread_flag_with_a_rom_and_other_flags_when_parsing_then_all_are_kept() {
    assert_eq!(
        parse(&["a.nds", "--3d-threads", "3", "--no-audio"]),
        Ok(Options {
            rom: Some(PathBuf::from("a.nds")),
            no_audio: true,
            threads_3d: Some(3),
            ..Options::default()
        })
    );
}

// --------------------------------------------------------------------------------- network

#[test]
fn given_the_network_options_when_parsing_then_the_options_carry_them() {
    let args = [
        "game.nds",
        "--network",
        "--dns",
        "192.0.2.53",
        "--network-settings",
        "me.bin",
    ];
    assert_eq!(
        parse(&args),
        Ok(Options {
            network: true,
            dns: Some(Ipv4Addr::new(192, 0, 2, 53)),
            network_settings: Some(PathBuf::from("me.bin")),
            ..rom_only("game.nds")
        })
    );
}

#[test]
fn given_no_network_option_when_parsing_then_the_network_is_off() {
    assert_eq!(
        parse(&["game.nds"]).map(|options| options.network),
        Ok(false)
    );
}

/// The message of the usage error for `args`, empty when there is none.
fn refusal(args: &[&str]) -> String {
    parse(args).err().map_or(String::new(), |error| error.0)
}

#[test]
fn given_network_options_that_do_not_fit_when_parsing_then_each_is_a_usage_error() {
    let refused = [
        refusal(&["--network"]),
        refusal(&["game.nds", "--dns", "192.0.2.53"]),
        refusal(&["game.nds", "--network-settings", "me.bin"]),
        refusal(&["game.nds", "--network", "--dns"]),
        refusal(&["game.nds", "--network", "--dns", "::1"]),
        refusal(&["game.nds", "--network", "--network-settings"]),
        refusal(&["game.nds", "--network", "--network"]),
    ];
    let expected = [
        "--network needs a ROM",
        "--dns and --network-settings need --network",
        "--dns and --network-settings need --network",
        "--dns needs an address",
        "--dns needs an IPv4 address, not ::1",
        "--network-settings needs a path",
        "unknown option --network",
    ];
    assert_eq!(refused, expected);
}

#[test]
fn given_a_volume_when_parsing_then_the_options_carry_it() {
    let volumes = ["0", "60", "100"].map(|percent| {
        let options = parse(&["--volume", percent, "a.nds"]).expect("a volume");
        options.volume.map(Volume::percent)
    });
    assert_eq!(volumes, [Some(0), Some(60), Some(100)]);
}

#[test]
fn given_a_volume_out_of_range_or_missing_when_parsing_then_each_is_a_usage_error() {
    let message = |args: &[&str]| parse(args).unwrap_err().to_string();
    let range = |text| format!("--volume needs a whole number from 0 to 100, not {text}\n{USAGE}");
    assert_eq!(message(&["--volume", "101"]), range("101"));
    assert_eq!(message(&["--volume", "-5"]), range("-5"));
    assert_eq!(message(&["--volume", "loud"]), range("loud"));
    assert_eq!(
        message(&["--volume"]),
        format!("--volume needs a number\n{USAGE}")
    );
}
