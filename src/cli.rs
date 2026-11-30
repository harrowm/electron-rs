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
    --plus3         fit the Plus 3 disc system (Plus 1 is fitted unless --no-plus1)
    --dfs           with the Plus 3, start in DFS instead of ADFS (implies --plus3)
    --no-plus1      leave the Plus 1 off (no joysticks, printer or expansion ROM)
    --disk FILE     put a disc image (.adf .adl .ssd .dsd) in drive 0 (implies --plus3)
    --disk1 FILE    ... in drive 1
    --debug         open all the debugger windows
    -h, --help      show this message
";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub rom_dir: Option<PathBuf>,
    pub tape: Option<PathBuf>,
    pub debug: bool,
    pub plus3: bool,
    pub dfs: bool,
    pub no_plus1: bool,
    pub disks: [Option<PathBuf>; 2],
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
            "--plus3" => options.plus3 = true,
            "--dfs" => {
                options.plus3 = true;
                options.dfs = true;
            }
            "--no-plus1" => options.no_plus1 = true,
            "--disk" | "--disk1" => {
                let file = args.next().ok_or(format!("{arg} needs a file name"))?;
                options.disks[(arg == "--disk1") as usize] = Some(PathBuf::from(file));
                options.plus3 = true;
            }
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
    fn expansion_options() {
        let o = parse_str(&["--no-plus1", "--disk", "a.adf", "--disk1", "b.ssd"]).unwrap();
        assert!(o.no_plus1 && o.plus3, "a disc implies the Plus 3");
        assert_eq!(
            o.disks,
            [Some(PathBuf::from("a.adf")), Some(PathBuf::from("b.ssd"))]
        );
        let o = parse_str(&["--plus3"]).unwrap();
        assert!(o.plus3 && !o.no_plus1 && o.disks == [None, None]);
        let o = parse_str(&["--dfs"]).unwrap();
        assert!(o.plus3 && o.dfs, "--dfs implies the Plus 3");
        assert!(!parse_str(&["--plus3"]).unwrap().dfs);
        assert!(parse_str(&["--disk"]).unwrap_err().contains("--disk needs"));
    }

    #[test]
    fn mistakes_are_reported() {
        assert!(parse_str(&["--tape"]).unwrap_err().contains("needs a file"));
        assert!(parse_str(&["--bogus"]).unwrap_err().contains("--bogus"));
        assert!(parse_str(&["a", "b"]).unwrap_err().contains("only one"));
    }
}
