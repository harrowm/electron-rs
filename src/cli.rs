//! The command line.

use std::path::PathBuf;

pub const USAGE: &str = "\
electron-rs: an Acorn Electron emulator

USAGE:
    electron-rs [OPTIONS] [ROM_DIR]

ARGS:
    ROM_DIR         folder holding os100.rom and basic2.rom (default: roms/,
                    then the folder beside the program)

OPTIONS:
    --tape FILE     put a UEF tape (plain or .gz) in the cassette recorder
    --debug         open all the debugger windows
    -h, --help      show this message
";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub rom_dir: Option<PathBuf>,
    pub tape: Option<PathBuf>,
    pub debug: bool,
    pub help: bool,
}

/// Read the arguments (without the program name).
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => options.help = true,
            "--debug" => options.debug = true,
            "--tape" => {
                let file = args.next().ok_or("--tape needs a file name")?;
                options.tape = Some(PathBuf::from(file));
            }
            other if other.starts_with('-') => return Err(format!("unknown option {other}")),
            folder => {
                if options.rom_dir.replace(PathBuf::from(folder)).is_some() {
                    return Err("only one ROM folder can be given".to_string());
                }
            }
        }
    }
    Ok(options)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_str(args: &[&str]) -> Result<Options, String> {
        parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn no_arguments_means_the_defaults() {
        assert_eq!(parse_str(&[]).unwrap(), Options::default());
    }

    #[test]
    fn options_and_a_rom_folder() {
        let o = parse_str(&["--tape", "game.uef", "--debug", "my-roms"]).unwrap();
        assert!(o.debug);
        assert_eq!(o.tape, Some(PathBuf::from("game.uef")));
        assert_eq!(o.rom_dir, Some(PathBuf::from("my-roms")));
        assert!(!o.help);
        assert!(parse_str(&["-h"]).unwrap().help);
        assert!(parse_str(&["--help"]).unwrap().help);
    }

    #[test]
    fn mistakes_are_reported() {
        assert!(parse_str(&["--tape"]).unwrap_err().contains("needs a file"));
        assert!(parse_str(&["--bogus"]).unwrap_err().contains("--bogus"));
        assert!(parse_str(&["a", "b"]).unwrap_err().contains("only one"));
    }
}
