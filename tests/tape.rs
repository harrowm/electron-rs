//! Tape: SAVE a program with the real OS, and LOAD it back, through the
//! ULA's cassette transmitter and receiver.
mod common;

use electron_rs::machine::tape::TapeImage;

fn run_frames(e: &mut electron_rs::machine::Electron, frames: u32) {
    for _ in 0..frames {
        e.run_frame();
    }
}

fn screen_has(e: &electron_rs::machine::Electron, text: &str) -> bool {
    e.screen_string().contains(text)
}

#[test]
fn save_then_load_through_the_cassette_round_trips_a_program() {
    let Some(mut e) = common::booted_electron(300) else {
        return;
    };
    common::type_text(&mut e, "*TAPE\n10 PRINT \"HELLO FROM TAPE\"\n");
    common::type_text(&mut e, "SAVE \"HI\"\n");
    run_frames(&mut e, 20);
    assert!(
        screen_has(&e, "RECORD then RETURN"),
        "prompt:\n{}",
        e.screen_string()
    );
    common::tap(&mut e, "RETURN", false);
    // Leader, header and data take a few seconds at 1200 baud.
    run_frames(&mut e, 50 * 12);
    let recording = e.bus.tape.take_recording();
    let files = recording.catalogue();
    assert_eq!(
        files.len(),
        1,
        "one file on the tape: {files:?}\n{}",
        e.screen_string()
    );
    assert_eq!(files[0].name, "HI");
    assert!(files[0].complete);
    assert!(
        files[0].length > 10 && files[0].length < 100,
        "{} bytes",
        files[0].length
    );

    // Through a UEF file, as the menu would do it.
    let image = TapeImage::from_uef(&recording.to_uef()).unwrap();

    common::type_text(&mut e, "NEW\n");
    common::type_text(&mut e, "LOAD \"HI\"\n");
    e.bus.tape.insert(image);
    run_frames(&mut e, 20);
    assert!(
        screen_has(&e, "Searching"),
        "searching:\n{}",
        e.screen_string()
    );
    common::tap(&mut e, "RETURN", false); // "Press PLAY then RETURN"
    run_frames(&mut e, 50 * 15);
    assert!(
        screen_has(&e, "HI") && !screen_has(&e, "Bad") && !screen_has(&e, "Data?"),
        "loaded:\n{}",
        e.screen_string()
    );
    common::type_text(&mut e, "LIST\n");
    run_frames(&mut e, 40);
    assert!(
        screen_has(&e, "10PRINT\"HELLO FROM TAPE\"")
            || screen_has(&e, "10 PRINT \"HELLO FROM TAPE\""),
        "program listed:\n{}",
        e.screen_string()
    );
    common::type_text(&mut e, "RUN\n");
    run_frames(&mut e, 40);
    assert!(
        e.screen_string()
            .lines()
            .any(|l| l.trim() == "HELLO FROM TAPE"),
        "program runs:\n{}",
        e.screen_string()
    );
}
