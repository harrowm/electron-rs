//! Sound: the real OS plays a note through the ULA's counter and speaker.
mod common;

/// Rising crossings of the 0.5 level, which is how often the wave repeats.
fn rising_crossings(samples: &[f32]) -> usize {
    samples
        .windows(2)
        .filter(|w| w[0] < 0.5 && w[1] >= 0.5)
        .count()
}

#[test]
fn sound_1_minus_15_53_plays_a_note_of_about_269_hz() {
    let Some(mut e) = common::booted_electron(300) else {
        return;
    };
    e.bus.sampler.enabled = true;
    // 44.1 kHz samples of the speaker.
    common::type_text(&mut e, "SOUND 1,-15,53,100\n");
    e.bus.sampler.take_samples(); // keep only what the note makes
    let mut samples = Vec::new();
    for _ in 0..100 {
        e.run_frame();
        samples.extend(e.bus.sampler.take_samples());
    }
    // Find a stretch that is certainly the note: where the speaker moves.
    let moving: Vec<f32> = samples
        .windows(441)
        .find(|w| w.iter().any(|&s| s > 0.9) && w.iter().any(|&s| s < 0.1))
        .expect("the speaker was heard")
        .to_vec();
    assert!(moving.len() == 441);
    // Count a whole second of the note if it lasts that long, else scale.
    let start = samples.iter().position(|&s| s > 0.9).unwrap();
    let note: &[f32] = &samples[start..];
    let seconds = note.len() as f64 / 44_100.0;
    let note_hz = rising_crossings(note) as f64 / seconds;
    // The OS wrote 116 to FE06: 16 MHz / (2 x (256 x 116 + 1)) = 269.4 Hz.
    // (SOUND's duration of 100 is 5 seconds; we listen for 2.)
    assert!(
        (266.0..=272.0).contains(&note_hz) && note.len() > 20_000,
        "{note_hz} Hz over {seconds} s"
    );
}

#[test]
fn the_speaker_is_silent_at_the_prompt() {
    let Some(mut e) = common::booted_electron(100) else {
        return;
    };
    e.bus.sampler.enabled = true;
    e.bus.sampler.take_samples();
    for _ in 0..20 {
        e.run_frame();
    }
    let samples = e.bus.sampler.take_samples();
    assert!(samples.len() > 15_000);
    let first = samples[0];
    assert!(
        samples.iter().all(|&s| (s - first).abs() < 1e-3),
        "a still speaker gives a flat line"
    );
}
