//! The `electron-menu` command line.

use super::build::{self, Placed};
use super::catalogue::{self, Catalogue};
use super::source;
use super::verify;
use std::path::PathBuf;

/// The publishers collected when none is named.
pub const DEFAULT_COMPANIES: [&str; 2] = ["Acornsoft", "A&F"];

pub const HELP: &str = "\
electron-menu: build a menu and disc images from a collection of Electron tapes

usage: electron-menu COMMAND [options]

commands:
  scan      read the archive and (re)write the catalogue
  verify    start every title not yet tried (its tape, and a disc made from it on an SD card)
  why TITLE explain what one title does from the card: its calls, what it printed, the screen
  trace     play every tape and record what its loaders ask the filing system for
  build     write the card (MMB) or discs, and the menu, for the titles that worked
  list      show the catalogue
  all       scan, verify and build

options:
  --all              every publisher in the collection (a title is filed under the first one named)
  --company NAME     a publisher to collect, as TOSEC spells it (repeat for several;
                     default: Acornsoft and A&F)
  --catalogue FILE   the catalogue (default catalogue/electron.json)
  --archive FILE     a TOSEC zip of Electron tapes (default: download it once into the cache)
  --ssd-archive FILE the TOSEC zip of Electron disc images (default: download it once)
  --cache DIR        where downloads are kept (default ~/.cache/electron-menu)
  --roms DIR         the ROM folder (default roms)
  --out DIR          where the discs go (default menu-out)
  --shots DIR        with verify: write a picture of how every run ended
  --only TEXT        with build: just the titles whose names contain TEXT (repeat for several);
                     a small floppy set is the way to try games on a disc
  --format mmb|ssd   with build: one MMB for an SD card (default), or floppy .ssd discs
";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub command: String,
    /// The title `why` is asked about.
    pub title: Option<String>,
    /// The publishers to collect (see `DEFAULT_COMPANIES`).
    pub companies: Vec<String>,
    pub catalogue: Option<PathBuf>,
    pub all: bool,
    pub archive: Option<PathBuf>,
    /// The TOSEC disc collection's zip (default: downloaded once into the cache).
    pub ssd_archive: Option<PathBuf>,
    pub cache: Option<PathBuf>,
    pub roms: PathBuf,
    pub out: PathBuf,
    pub shots: Option<PathBuf>,
    pub format: Format,
    /// With `build`: only the titles whose names contain one of these (any case).
    pub only: Vec<String>,
}

/// What `build` writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// One MMB file for an SD card (the default).
    Mmb,
    /// A series of floppy `.ssd` discs.
    Ssd,
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let mut args = args.into_iter();
    let command = args.next().ok_or("no command given")?;
    if matches!(command.as_str(), "-h" | "--help" | "help") {
        return Err(HELP.to_string());
    }
    if !["scan", "verify", "trace", "build", "list", "why", "all"].contains(&command.as_str()) {
        return Err(format!("unknown command {command}"));
    }
    let title = if command == "why" {
        Some(args.next().ok_or("why needs a title (or part of one)")?)
    } else {
        None
    };
    let mut o = Options {
        command,
        title,
        companies: Vec::new(),
        catalogue: None,
        all: false,
        archive: None,
        ssd_archive: None,
        cache: None,
        roms: PathBuf::from("roms"),
        out: PathBuf::from("menu-out"),
        shots: None,
        format: Format::Mmb,
        only: Vec::new(),
    };
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--all" => o.all = true,
            "--company" => o.companies.push(value("--company")?),
            "--catalogue" => o.catalogue = Some(value("--catalogue")?.into()),
            "--archive" => o.archive = Some(value("--archive")?.into()),
            "--ssd-archive" => o.ssd_archive = Some(value("--ssd-archive")?.into()),
            "--cache" => o.cache = Some(value("--cache")?.into()),
            "--roms" => o.roms = value("--roms")?.into(),
            "--out" => o.out = value("--out")?.into(),
            "--shots" => o.shots = Some(value("--shots")?.into()),
            "--only" => o.only.push(value("--only")?),
            "--format" => {
                o.format = match value("--format")?.as_str() {
                    "mmb" => Format::Mmb,
                    "ssd" => Format::Ssd,
                    other => return Err(format!("--format is mmb or ssd, not {other}")),
                }
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(o)
}

impl Options {
    fn catalogue_path(&self) -> PathBuf {
        self.catalogue
            .clone()
            .unwrap_or_else(|| PathBuf::from("catalogue/electron.json"))
    }

    /// The publishers to collect: those asked for, else the defaults.
    fn companies(&self) -> Vec<String> {
        if self.companies.is_empty() {
            DEFAULT_COMPANIES.iter().map(|c| c.to_string()).collect()
        } else {
            self.companies.clone()
        }
    }

    fn archive_path(&self) -> Result<PathBuf, String> {
        if let Some(path) = &self.archive {
            return Ok(path.clone());
        }
        let path = source::cache_folder(self.cache.as_deref()).join(source::TOSEC_GAMES_FILE);
        if !path.exists() {
            eprintln!("downloading {}", source::TOSEC_GAMES_URL);
        }
        source::download(source::TOSEC_GAMES_URL, &path)?;
        Ok(path)
    }
}

impl Options {
    /// The TOSEC disc collection's zip, downloaded into the cache if need be.
    fn ssd_path(&self) -> Result<PathBuf, String> {
        if let Some(path) = &self.ssd_archive {
            return Ok(path.clone());
        }
        let path = source::cache_folder(self.cache.as_deref()).join(source::TOSEC_DISCS_FILE);
        if !path.exists() {
            eprintln!("downloading {}", source::TOSEC_DISCS_URL);
        }
        source::download(source::TOSEC_DISCS_URL, &path)?;
        Ok(path)
    }
}

fn archive_name(o: &Options) -> Result<String, String> {
    Ok(o.archive_path()?
        .file_name()
        .map_or(String::new(), |n| n.to_string_lossy().to_string()))
}

fn do_scan(o: &Options) -> Result<Catalogue, String> {
    let path = o.catalogue_path();
    let mut catalogue = Catalogue::load(&path).unwrap_or_default();
    let entries = source::read_uefs(&o.archive_path()?)?;
    let ssds = source::read_ssds(&o.ssd_path()?)?;
    let companies = if o.all {
        let mut owners: Vec<String> = entries
            .iter()
            .chain(&ssds)
            .filter_map(|e| super::tosec::TosecName::parse(&e.path))
            .map(|n| n.owner())
            .collect();
        owners.sort_by_key(|c| c.to_lowercase());
        owners.dedup_by_key(|c| c.to_lowercase());
        owners
    } else {
        o.companies()
    };
    for company in &companies {
        let fresh = catalogue::scan(&archive_name(o)?, &entries, company, Some(&catalogue));
        if !fresh.titles.is_empty() {
            println!("{} titles by {company}", fresh.titles.len());
        }
        catalogue.merge_company(company, fresh);
    }
    // The disc images in the TOSEC collection: used in preference to a tape once
    // they have been seen to run.
    for company in &companies {
        let fresh = catalogue::scan_discs(&ssds, company, &catalogue.discs);
        if !fresh.is_empty() {
            println!("{} disc images by {company}", fresh.len());
        }
        catalogue.merge_company_discs(company, fresh);
    }
    catalogue.save(&path)?;
    println!("{} titles -> {}", catalogue.titles.len(), path.display());
    Ok(catalogue)
}

fn do_verify(o: &Options, mut catalogue: Catalogue) -> Result<Catalogue, String> {
    let entries = source::read_uefs(&o.archive_path()?)?;
    verify::verify_catalogue(
        &mut catalogue,
        &entries,
        &o.roms,
        o.shots.as_deref(),
        &|line| println!("{line}"),
    );
    verify::verify_discs(
        &mut catalogue,
        &source::read_ssds(&o.ssd_path()?)?,
        &o.roms,
        o.shots.as_deref(),
        &|line| println!("{line}"),
    );
    verify::verify_url_discs(
        &mut catalogue,
        &source::cache_folder(o.cache.as_deref()),
        &o.roms,
        o.shots.as_deref(),
        &|line| println!("{line}"),
    );
    catalogue.save(&o.catalogue_path())?;
    Ok(catalogue)
}

fn do_build(o: &Options, catalogue: &Catalogue) -> Result<(), String> {
    let chosen;
    let catalogue = if o.only.is_empty() {
        catalogue
    } else {
        let mut c = catalogue.clone();
        let wanted = |name: &str| {
            let name = name.to_ascii_lowercase();
            o.only
                .iter()
                .any(|t| name.contains(&t.to_ascii_lowercase()))
        };
        for t in &mut c.titles {
            t.include = Some(t.on_menu() && wanted(&t.title));
        }
        for d in &mut c.discs {
            d.include = Some(d.on_menu() && wanted(&d.title));
        }
        chosen = c;
        &chosen
    };
    let entries = source::read_uefs(&o.archive_path()?)?;
    let conversions = super::archive::conversions(catalogue, &entries)?;
    let items: Vec<_> = conversions.iter().map(|(t, c)| (*t, c)).collect();
    std::fs::create_dir_all(&o.out).map_err(|e| format!("{}: {e}", o.out.display()))?;
    let stem = "electron";
    let name = "ELECTRON";
    let wanted = catalogue.titles.len() + catalogue.discs.len();
    match o.format {
        Format::Mmb => {
            let placed = build::layout_card(&items);
            let cache = source::cache_folder(o.cache.as_deref());
            let ssds = source::read_ssds(&o.ssd_path()?)?;
            let extras =
                super::archive::fetch_discs(catalogue, &ssds, &cache, &|line| eprintln!("{line}"));
            let card = build::build_mmb(&placed, &extras, name)?;
            let path = o.out.join(format!("{stem}.mmb"));
            std::fs::write(&path, card.to_bytes())
                .map_err(|e| format!("{}: {e}", path.display()))?;
            println!(
                "{} titles on an SD card image, {} ({} left off: see the catalogue)",
                placed.len() + extras.len(),
                path.display(),
                wanted - (placed.len() + extras.len())
            );
            println!(
                "try it: electron-rs --card {} --run '*MENU\\n'",
                path.display()
            );
        }
        Format::Ssd => {
            let reserved = build::floppy_menu_sectors(&items, name);
            let placed: Vec<Placed> = build::layout(&items, reserved);
            let discs = build::build_discs(&placed, name)?;
            for d in &discs {
                let path = o.out.join(format!("{stem}{}.ssd", d.number));
                std::fs::write(&path, d.image.to_bytes())
                    .map_err(|e| format!("{}: {e}", path.display()))?;
            }
            println!(
                "{} titles on {} discs in {} ({} left off: see the catalogue)",
                placed.len(),
                discs.len(),
                o.out.display(),
                wanted - placed.len()
            );
            println!(
                "try it: electron-rs --dfs --disk {}/{stem}1.ssd   then type *EXEC !BOOT",
                o.out.display()
            );
        }
    }
    Ok(())
}

/// What the recorded loader calls say about each title.
fn do_trace_report(catalogue: &Catalogue) {
    use super::loader::{Request, requests};
    let (mut blank, mut named_only) = (0, 0);
    for t in &catalogue.titles {
        let reqs = requests(&t.loader_calls);
        let has_blank = reqs.iter().any(|(r, _)| *r == Request::Blank);
        if has_blank {
            blank += 1;
        } else {
            named_only += 1;
        }
        println!(
            "\n{} ({}){}",
            t.title,
            t.year,
            if has_blank {
                "  ** asks for a nameless file"
            } else {
                ""
            }
        );
        for (r, call) in reqs.iter().take(12) {
            println!(
                "   {}{call}",
                if *r == Request::Blank { "!! " } else { "   " }
            );
        }
        if reqs.len() > 12 {
            println!("   ... and {} more", reqs.len() - 12);
        }
    }
    println!(
        "\n{blank} titles ask for a nameless file after the first; {named_only} ask only for names"
    );
}

fn do_list(catalogue: &Catalogue) {
    for t in &catalogue.titles {
        let word = |r: &Option<verify::Outcome>| r.as_ref().map_or("-", verify::Outcome::word);
        println!(
            "{:<42} {:<5} tape {:<8} disc {:<8} {}{}",
            t.title,
            t.year,
            word(&t.tape_result),
            word(&t.disc_result),
            if t.on_menu() { "MENU " } else { "" },
            t.problems.first().map_or("", String::as_str)
        );
    }
    let total = catalogue.titles.len();
    let tape = catalogue
        .titles
        .iter()
        .filter(|t| t.tape_result.as_ref().is_some_and(|r| r.is_ok()))
        .count();
    let menu = catalogue.titles.iter().filter(|t| t.on_menu()).count();
    println!("{total} titles; {tape} run from tape; {menu} on the menu");
}

pub fn run(args: impl IntoIterator<Item = String>) -> Result<(), String> {
    let o = parse(args)?;
    match o.command.as_str() {
        "scan" => {
            do_scan(&o)?;
        }
        "verify" => {
            let c = Catalogue::load(&o.catalogue_path())?;
            do_verify(&o, c)?;
        }
        "why" => {
            let c = Catalogue::load(&o.catalogue_path())?;
            let wanted = o.title.clone().unwrap_or_default().to_ascii_lowercase();
            // `disc:NAME` is the TOSEC disc image of that name rather than its tape.
            if let Some(name) = wanted.strip_prefix("disc:") {
                let disc = c
                    .discs
                    .iter()
                    .find(|d| d.title.to_ascii_lowercase().contains(name))
                    .ok_or(format!("no disc image matches {name:?}"))?;
                let image = if disc.entry.is_some() {
                    let ssds = source::read_ssds(&o.ssd_path()?)?;
                    ssds.iter()
                        .find(|e| Some(&e.path) == disc.entry.as_ref())
                        .map(|e| e.bytes.clone())
                        .ok_or("the disc image is not in the collection")?
                } else {
                    // Given by an address: fetched once into the cache.
                    let file = source::cache_folder(o.cache.as_deref())
                        .join(format!("{}.ssd", super::tosec::slug(&disc.id)));
                    source::download(&disc.url, &file)?;
                    std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?
                };
                println!("== {} ({}) disc image", disc.title, disc.year);
                print!("{}", verify::diagnose_disc_image(&o.roms, &image)?);
                return Ok(());
            }
            let title = c
                .titles
                .iter()
                .find(|t| t.title.to_ascii_lowercase().contains(&wanted))
                .ok_or(format!("no title matches {wanted:?}"))?;
            let entries = source::read_uefs(&o.archive_path()?)?;
            let entry = entries
                .iter()
                .find(|e| e.path == title.source.entry)
                .ok_or("the title's file is not in the archive")?;
            let tape = crate::machine::tape::TapeImage::from_uef(&entry.bytes)?;
            let conversion = super::convert::convert_tape(&tape, title.tape_backed);
            println!("== {} ({})", title.title, title.year);
            print!("{}", verify::diagnose(&o.roms, &conversion)?);
        }
        "trace" => {
            let mut c = Catalogue::load(&o.catalogue_path())?;
            let entries = source::read_uefs(&o.archive_path()?)?;
            verify::trace_catalogue(&mut c, &entries, &o.roms, &|line| println!("{line}"));
            c.save(&o.catalogue_path())?;
            do_trace_report(&c);
        }
        "build" => do_build(&o, &Catalogue::load(&o.catalogue_path())?)?,
        "list" => do_list(&Catalogue::load(&o.catalogue_path())?),
        _ => {
            let c = do_scan(&o)?;
            let c = do_verify(&o, c)?;
            do_list(&c);
            do_build(&o, &c)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_str(args: &[&str]) -> Result<Options, String> {
        parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn commands_and_options() {
        let o = parse_str(&["all"]).unwrap();
        assert!(o.companies.is_empty());
        assert_eq!(o.companies(), ["Acornsoft", "A&F"]);
        assert_eq!(o.catalogue_path(), PathBuf::from("catalogue/electron.json"));
        let o = parse_str(&[
            "build",
            "--company",
            "Superior Software",
            "--out",
            "x",
            "--roms",
            "r",
        ])
        .unwrap();
        assert_eq!(o.command, "build");
        assert_eq!(o.companies(), ["Superior Software"]);
        assert_eq!((o.out, o.roms), (PathBuf::from("x"), PathBuf::from("r")));
        let o = parse_str(&[
            "scan",
            "--catalogue",
            "c.json",
            "--archive",
            "a.zip",
            "--cache",
            "k",
        ])
        .unwrap();
        assert_eq!(o.catalogue_path(), PathBuf::from("c.json"));
        assert_eq!(o.archive_path().unwrap(), PathBuf::from("a.zip"));
        assert_eq!(o.cache, Some(PathBuf::from("k")));
        assert_eq!(o.format, Format::Mmb);
        assert_eq!(
            parse_str(&["build", "--format", "ssd"]).unwrap().format,
            Format::Ssd
        );
    }

    #[test]
    fn mistakes_are_reported() {
        assert!(parse_str(&[]).unwrap_err().contains("no command"));
        assert!(
            parse_str(&["dance"])
                .unwrap_err()
                .contains("unknown command")
        );
        assert!(
            parse_str(&["scan", "--bogus"])
                .unwrap_err()
                .contains("--bogus")
        );
        assert!(
            parse_str(&["scan", "--out"])
                .unwrap_err()
                .contains("needs a value")
        );
        assert!(parse_str(&["--help"]).unwrap_err().contains("usage:"));
        assert!(
            parse_str(&["build", "--format", "zip"])
                .unwrap_err()
                .contains("mmb or ssd")
        );
    }
}
