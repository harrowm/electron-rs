//! The program itself, as the release workflow's smoke test runs it: `--help`
//! prints the usage and a mistake on the command line is refused with status
//! 2 (not a crash). No window is opened.
use std::process::Command;

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_electron-rs"))
        .args(args)
        .output()
        .expect("the program runs")
}

#[test]
fn help_prints_the_usage_and_exits_cleanly() {
    let output = run(&["--help"]);
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains("USAGE:") && text.contains("electron-rs [OPTIONS]"),
        "{text}"
    );
    for option in ["--tape", "--disk", "--plus3", "--no-plus1", "--debug"] {
        assert!(text.contains(option), "{option} in the usage");
    }
}

#[test]
fn a_mistake_on_the_command_line_is_refused_with_status_2() {
    for args in [&["--no-such-option"][..], &["--tape"][..], &["a", "b"][..]] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let text = String::from_utf8_lossy(&output.stderr);
        assert!(
            text.contains("electron-rs:") && text.contains("USAGE:"),
            "{text}"
        );
    }
}
