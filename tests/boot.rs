//! The real OS and BASIC ROMs, running on our ULA and bus.
mod common;

#[test]
fn boots_to_the_basic_prompt() {
    let Some(electron) = common::booted_electron(300) else {
        return;
    };
    let screen = electron.screen_string();
    println!("{screen}");
    assert!(screen.contains("Acorn Electron"), "banner:\n{screen}");
    assert!(screen.contains("BASIC"), "language:\n{screen}");
    assert!(
        screen.lines().last().unwrap().starts_with('>'),
        "prompt:\n{screen}"
    );
}

#[test]
fn the_banner_and_prompt_are_exactly_what_the_os_draws() {
    let Some(electron) = common::booted_electron(300) else {
        return;
    };
    let rows = electron.screen_text().unwrap();
    assert_eq!(rows[0], "");
    assert!(rows[1].starts_with("Acorn Electron"));
    assert_eq!(rows[3], "BASIC");
    assert_eq!(rows[5], ">_", "the prompt and the OS's underline cursor");
    assert!(rows[6..].iter().all(|r| r.is_empty()));
    assert_eq!(electron.bus.ula.mode.number(), 6, "start-up mode");
}

#[test]
fn basic_runs_a_typed_command() {
    let Some(mut electron) = common::booted_electron(300) else {
        return;
    };
    common::type_text(&mut electron, "PRINT 6*7\n");
    for _ in 0..20 {
        electron.run_frame();
    }
    let screen = electron.screen_string();
    println!("{screen}");
    assert!(
        screen.lines().any(|r| r.trim() == "42"),
        "answer printed:\n{screen}"
    );
}

#[test]
fn a_basic_program_runs() {
    let Some(mut electron) = common::booted_electron(300) else {
        return;
    };
    common::type_text(&mut electron, "10 FOR I=1 TO 3:PRINT I*I:NEXT\nRUN\n");
    for _ in 0..40 {
        electron.run_frame();
    }
    let screen = electron.screen_string();
    println!("{screen}");
    let numbers: Vec<&str> = screen
        .lines()
        .map(str::trim)
        .filter(|r| r.parse::<u32>().is_ok())
        .collect();
    assert_eq!(numbers, ["1", "4", "9"], "in:\n{screen}");
}

#[test]
fn mode_changes_reach_the_ula() {
    let Some(mut electron) = common::booted_electron(300) else {
        return;
    };
    common::type_text(&mut electron, "MODE 3\n");
    for _ in 0..40 {
        electron.run_frame();
    }
    assert_eq!(electron.bus.ula.mode.number(), 3);
    common::type_text(&mut electron, "MODE 1\n");
    for _ in 0..40 {
        electron.run_frame();
    }
    assert_eq!(electron.bus.ula.mode.number(), 1);
}
