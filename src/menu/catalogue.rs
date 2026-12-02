//! The JSON database of titles: what each is, which copy of it was chosen, what
//! is on its tape, how it starts from a disc, and what happened when it was
//! tried. It is written in a fixed order with fixed formatting so that changes
//! to it are readable in git, and hand-written fields (`notes`, `include`) are
//! kept when the catalogue is refreshed.

use super::convert::{self, Start};
use super::source::Entry;
use super::tosec::{TosecName, slug};
use super::verify::Outcome;
use crate::machine::tape::TapeImage;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// A disc whose last picture matches the tape's by less than this (percent) is
/// left off the menu.
pub const MIN_SIMILARITY: u32 = 40;

/// Bump when the file's layout changes in a way old readers cannot cope with.
pub const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileInfo {
    pub name: String,
    pub load: String,
    pub exec: String,
    pub length: usize,
}

/// The archive entry a title came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRef {
    /// The archive's name, as given to `scan`.
    pub archive: String,
    /// The path inside it.
    pub entry: String,
    /// A fingerprint of the file, so results are kept only while it is unchanged.
    pub hash: String,
    /// TOSEC flags (`a` alternate, `h` hack, `b` bad dump ...).
    pub flags: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Title {
    pub id: String,
    pub title: String,
    pub year: String,
    pub publishers: Vec<String>,
    pub source: SourceRef,
    /// The files on the tape, in order.
    pub tape_files: Vec<FileInfo>,
    /// How to start it from a disc made from the tape, if that can be tried.
    pub start: Option<Start>,
    /// What stands in the way of that working, in words.
    pub problems: Vec<String>,
    /// What happened when the tape was played in the emulator.
    pub tape_result: Option<Outcome>,
    /// What happened when the disc made from the tape was started.
    pub disc_result: Option<Outcome>,
    /// How much the disc's final picture looks like the tape's, as a percentage
    /// (see [`super::verify::similarity`]): a disc that ends somewhere else than
    /// the tape did has probably not loaded all of the game.
    #[serde(default)]
    pub disc_similarity: Option<u32>,
    /// The filing-system calls the programs on the tape make when it is played
    /// (`electron-menu trace`): what each loader really asks for.
    #[serde(default)]
    pub loader_calls: Vec<String>,
    /// Hand-written. Never replaced by a refresh.
    #[serde(default)]
    pub notes: String,
    /// Hand-written: `true` to put it on the menu even if it failed, `false` to
    /// leave it off even if it worked. Never replaced by a refresh.
    #[serde(default)]
    pub include: Option<bool>,
    /// Hand-written: keep the title as its tape on the card, played into the emulator's
    /// cassette deck, for a tape whose loader cannot be turned into disc files (Elite's
    /// reads 76 blocks with the cassette OS itself). See [`super::convert::tape_backed`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tape_backed: bool,
}

impl Title {
    /// Does it go on the menu? A hand-written `include` decides; otherwise the game
    /// must have run from the card. How much it looked like the tape (`disc_similarity`)
    /// is only a hint for a human: a game with a random demo mode or a tape that our
    /// emulator cannot judge differs from its own tape without being wrong.
    pub fn on_menu(&self) -> bool {
        self.include.unwrap_or_else(|| match &self.disc_result {
            Some(r) if r.is_ok() => true,
            // A blank picture that is the tape's own blank picture (a game that turns
            // the screen off while it loads, say) is the tape's behaviour.
            Some(Outcome::Blank) => self.disc_similarity.is_some_and(|s| s >= 70),
            _ => false,
        })
    }
}

impl DiscTitle {
    /// Does it go on the menu? A hand-written `include` decides; a disc from the
    /// TOSEC collection must have been tried and have run; one given by address (put
    /// there by hand) is trusted.
    pub fn on_menu(&self) -> bool {
        self.include.unwrap_or_else(|| match &self.disc_result {
            Some(r) => r.is_ok(),
            None => self.entry.is_none(),
        })
    }

    /// The name to compare with a tape title's (see [`same_game`]).
    pub fn game_key(&self) -> String {
        game_key(&self.title)
    }
}

/// A title as a key for "is this the same game": letters and digits only, without a
/// leading `Acornsoft` or `Electron` (`Acornsoft Meteors` on tape, `Electron
/// Meteors` on disc).
pub fn game_key(title: &str) -> String {
    let key = slug(title);
    for prefix in ["acornsoft", "electron"] {
        if let Some(rest) = key.strip_prefix(prefix)
            && !rest.is_empty()
        {
            return rest.to_string();
        }
    }
    key
}

/// A game published as a disc image that boots itself, put on the card as it is
/// (it is fetched once from `url`, not made from a tape).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscTitle {
    pub id: String,
    pub title: String,
    pub year: String,
    pub publishers: Vec<String>,
    /// Where the `.ssd` comes from: an address, or empty when it is an entry of the
    /// TOSEC disc collection (see `entry`).
    #[serde(default)]
    pub url: String,
    /// The path of the image inside the TOSEC disc collection's zip, if it is there.
    #[serde(default)]
    pub entry: Option<String>,
    /// What happened when the disc was booted from the card (zip entries only).
    #[serde(default)]
    pub disc_result: Option<Outcome>,
    /// What it is and why it is here (hand-written).
    #[serde(default)]
    pub notes: String,
    /// `false` to leave it off the menu.
    #[serde(default)]
    pub include: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalogue {
    pub version: u32,
    pub titles: Vec<Title>,
    /// Disc images to add as they are (kept when the catalogue is refreshed).
    #[serde(default)]
    pub discs: Vec<DiscTitle>,
}

impl Default for Catalogue {
    fn default() -> Self {
        Catalogue {
            version: VERSION,
            titles: Vec::new(),
            discs: Vec::new(),
        }
    }
}

/// A fingerprint of some bytes (FNV-1a, 64 bits, in hex).
pub fn fingerprint(bytes: &[u8]) -> String {
    let h = bytes.iter().fold(0xcbf29ce484222325u64, |h, &b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    });
    format!("{h:016x}")
}

/// The disc images in the TOSEC disc collection by `company` (the plainest copy
/// of each title; a title on several discs of a set is left out), keeping what
/// `previous` knew of them.
pub fn scan_discs(entries: &[Entry], company: &str, previous: &[DiscTitle]) -> Vec<DiscTitle> {
    let mut best: BTreeMap<String, (TosecName, &Entry)> = BTreeMap::new();
    for entry in entries {
        let Some(name) = TosecName::parse(&entry.path) else {
            continue;
        };
        let file = entry.path.rsplit('/').next().unwrap_or("");
        if !name.published_by(company)
            || name.is_bad_dump()
            || file.contains("Disk ")
            || file.contains("Disc ")
        {
            continue;
        }
        let id = format!("{}/{}", slug(company), slug(&name.title));
        match best.get(&id) {
            Some((kept, _)) if kept.rank() <= name.rank() => {}
            _ => {
                best.insert(id, (name, entry));
            }
        }
    }
    best.into_iter()
        .map(|(id, (name, entry))| {
            let old = previous.iter().find(|d| d.id == id);
            let same = old.is_some_and(|o| o.entry.as_deref() == Some(entry.path.as_str()));
            DiscTitle {
                id,
                title: name.title,
                year: name.year,
                publishers: name.publishers,
                url: String::new(),
                entry: Some(entry.path.clone()),
                disc_result: old.filter(|_| same).and_then(|o| o.disc_result.clone()),
                notes: old.map(|o| o.notes.clone()).unwrap_or_default(),
                include: old.and_then(|o| o.include),
            }
        })
        .collect()
}

impl Catalogue {
    /// The tape titles and the disc titles that go on the menu: a disc version is
    /// used in preference to a tape one of the same game, once it has been seen to
    /// run (a tape title is left off when an included disc title has its key).
    pub fn menu_selection(&self) -> (Vec<&Title>, Vec<&DiscTitle>) {
        let discs: Vec<&DiscTitle> = self.discs.iter().filter(|d| d.on_menu()).collect();
        let keys: Vec<String> = discs.iter().map(|d| d.game_key()).collect();
        let tapes = self
            .titles
            .iter()
            .filter(|t| t.on_menu() && !keys.contains(&game_key(&t.title)))
            .collect();
        (tapes, discs)
    }

    /// Replace this catalogue's disc titles from the TOSEC collection for `company`.
    pub fn merge_company_discs(&mut self, company: &str, fresh: Vec<DiscTitle>) {
        let prefix = format!("{}/", slug(company));
        self.discs
            .retain(|d| !(d.entry.is_some() && d.id.starts_with(&prefix)));
        self.discs.extend(fresh);
        self.discs.sort_by_key(|d| d.title.to_lowercase());
    }

    /// Replace this catalogue's titles for `company` (those whose id starts with the
    /// company's slug) with `fresh`, keeping every other company's, in title order.
    pub fn merge_company(&mut self, company: &str, fresh: Catalogue) {
        let prefix = format!("{}/", slug(company));
        self.titles.retain(|t| !t.id.starts_with(&prefix));
        self.titles.extend(fresh.titles);
        self.titles.sort_by_key(|t| t.title.to_lowercase());
    }

    pub fn load(path: &Path) -> Result<Catalogue, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let catalogue: Catalogue =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if catalogue.version != VERSION {
            return Err(format!(
                "{} is version {}, this program reads version {VERSION}",
                path.display(),
                catalogue.version
            ));
        }
        Ok(catalogue)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        }
        let mut text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        text.push('\n');
        std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn find(&self, id: &str) -> Option<&Title> {
        self.titles.iter().find(|t| t.id == id)
    }
}

/// Read the titles by `company` out of an archive's entries and make a
/// catalogue of them, keeping what `previous` knew: results for a file that has
/// not changed, and the hand-written fields.
pub fn scan(
    archive: &str,
    entries: &[Entry],
    company: &str,
    previous: Option<&Catalogue>,
) -> Catalogue {
    // The best copy of each title: the lowest rank, and of those the first.
    let mut best: BTreeMap<String, (TosecName, &Entry)> = BTreeMap::new();
    for entry in entries {
        let Some(name) = TosecName::parse(&entry.path) else {
            continue;
        };
        if !name.published_by(company) || name.is_bad_dump() {
            continue;
        }
        let id = format!("{}/{}", slug(company), slug(&name.title));
        match best.get(&id) {
            Some((kept, _)) if kept.rank() <= name.rank() => {}
            _ => {
                best.insert(id, (name, entry));
            }
        }
    }
    let mut titles = Vec::new();
    for (id, (name, entry)) in best {
        let hash = fingerprint(&entry.bytes);
        let old = previous.and_then(|p| p.find(&id));
        let same_file = old.is_some_and(|o| o.source.hash == hash);
        let tape_backed = old.is_some_and(|o| o.tape_backed);
        let (tape_files, start, problems) = match TapeImage::from_uef(&entry.bytes) {
            Ok(tape) => {
                let files = tape.files();
                let infos = files
                    .iter()
                    .map(|f| FileInfo {
                        name: f.name.clone(),
                        load: format!("{:X}", f.load_address),
                        exec: format!("{:X}", f.exec_address),
                        length: f.data.len(),
                    })
                    .collect();
                let c = convert::convert_tape(&tape, tape_backed);
                (infos, c.start, c.problems)
            }
            Err(e) => (Vec::new(), None, vec![format!("not a readable UEF: {e}")]),
        };
        titles.push(Title {
            id,
            title: name.title,
            year: name.year,
            publishers: name.publishers,
            source: SourceRef {
                archive: archive.to_string(),
                entry: entry.path.clone(),
                hash,
                flags: name.flags,
            },
            tape_files,
            start,
            problems,
            tape_result: old
                .filter(|_| same_file)
                .and_then(|o| o.tape_result.clone()),
            disc_result: old
                .filter(|_| same_file)
                .and_then(|o| o.disc_result.clone()),
            disc_similarity: old.filter(|_| same_file).and_then(|o| o.disc_similarity),
            loader_calls: old
                .filter(|_| same_file)
                .map(|o| o.loader_calls.clone())
                .unwrap_or_default(),
            notes: old.map(|o| o.notes.clone()).unwrap_or_default(),
            include: old.and_then(|o| o.include),
            tape_backed,
        });
    }
    titles.sort_by_key(|t| t.title.to_lowercase());
    Catalogue {
        version: VERSION,
        titles,
        discs: previous.map(|p| p.discs.clone()).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::tape::{TapeChunk, TapeImage};

    /// A UEF holding one BASIC-looking file made of one block.
    fn uef(name: &str) -> Vec<u8> {
        let mut bytes = vec![0x2A];
        bytes.extend_from_slice(name.as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&0x1900u32.to_le_bytes());
        bytes.extend_from_slice(&0x8023u32.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes()); // block 0
        let data = [0x0D, 0x00, 0x0A, 0x05, 0x0D, 0xFF];
        bytes.extend_from_slice(&(data.len() as u16).to_le_bytes());
        bytes.push(0x80); // last block
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(&[0, 0]); // header CRC
        bytes.extend_from_slice(&data);
        bytes.extend_from_slice(&[0, 0]); // data CRC
        let tape = TapeImage {
            chunks: bytes.into_iter().map(TapeChunk::Byte).collect(),
        };
        tape.to_uef()
    }

    fn entry(path: &str, name: &str) -> Entry {
        Entry {
            path: path.to_string(),
            bytes: uef(name),
        }
    }

    #[test]
    fn only_the_companys_titles_are_kept_and_the_best_copy_wins() {
        let entries = [
            entry(
                "Zap (1983)(Acornsoft)[h]/Zap (1983)(Acornsoft)[h].uef",
                "ZAPH",
            ),
            entry("Zap (1983)(Acornsoft)/Zap (1983)(Acornsoft).uef", "ZAP"),
            entry("Other (1983)(Icon)/Other (1983)(Icon).uef", "OTHER"),
            entry(
                "Co-op (1984)(Aardvark - Acornsoft)/Co-op (1984)(Aardvark - Acornsoft).uef",
                "COOP",
            ),
            entry("readme.uef", "X"),
        ];
        let c = scan("test", &entries, "Acornsoft", None);
        let ids: Vec<&str> = c.titles.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            ids,
            ["acornsoft/zap"],
            "Co-op is filed under Aardvark, who are named first"
        );
        assert_eq!(scan("test", &entries, "Aardvark", None).titles.len(), 1);
        let zap = c.find("acornsoft/zap").unwrap();
        assert_eq!(
            zap.tape_files[0].name, "ZAP",
            "the plain copy, not the hack"
        );
        assert_eq!(zap.start.as_ref().unwrap().command(), "CHAIN \"ZAP\"");
        assert!(zap.source.flags.is_empty());
    }

    #[test]
    fn a_refresh_keeps_notes_and_results_while_the_file_is_unchanged() {
        let entries = [entry(
            "Zap (1983)(Acornsoft)/Zap (1983)(Acornsoft).uef",
            "ZAP",
        )];
        let mut first = scan("test", &entries, "Acornsoft", None);
        first.titles[0].notes = "fun".into();
        first.titles[0].include = Some(true);
        first.titles[0].disc_result = Some(Outcome::Running);
        let second = scan("test", &entries, "Acornsoft", Some(&first));
        assert_eq!(second, first);
        // A changed file forgets the result but not the notes.
        let changed = [entry(
            "Zap (1983)(Acornsoft)/Zap (1983)(Acornsoft).uef",
            "ZAP2",
        )];
        let third = scan("test", &changed, "Acornsoft", Some(&first));
        assert_eq!(third.titles[0].notes, "fun");
        assert_eq!(third.titles[0].include, Some(true));
        assert!(third.titles[0].disc_result.is_none());
    }

    #[test]
    fn a_refresh_keeps_a_title_tape_backed_and_starts_it_from_the_deck() {
        let entries = [entry(
            "Zap (1983)(Acornsoft)/Zap (1983)(Acornsoft).uef",
            "ZAP",
        )];
        let mut first = scan("test", &entries, "Acornsoft", None);
        assert!(!first.titles[0].tape_backed);
        assert!(!first.titles[0].start.as_ref().unwrap().is_tape());
        first.titles[0].tape_backed = true;
        let second = scan("test", &entries, "Acornsoft", Some(&first));
        assert!(second.titles[0].tape_backed);
        assert!(second.titles[0].start.as_ref().unwrap().is_tape());
        // The flag is only written when set.
        assert!(
            serde_json::to_string(&first.titles[0])
                .unwrap()
                .contains("tape_backed")
        );
        first.titles[0].tape_backed = false;
        assert!(
            !serde_json::to_string(&first.titles[0])
                .unwrap()
                .contains("tape_backed")
        );
    }

    #[test]
    fn what_goes_on_the_menu() {
        let entries = [entry(
            "Zap (1983)(Acornsoft)/Zap (1983)(Acornsoft).uef",
            "ZAP",
        )];
        let mut t = scan("test", &entries, "Acornsoft", None).titles.remove(0);
        assert!(!t.on_menu(), "untried");
        t.disc_result = Some(Outcome::Running);
        assert!(t.on_menu());
        t.disc_result = Some(Outcome::Blank);
        t.disc_similarity = None;
        assert!(!t.on_menu());
        t.disc_similarity = Some(90);
        assert!(t.on_menu(), "blank exactly as the tape was");
        t.disc_similarity = Some(30);
        assert!(!t.on_menu());
        t.include = Some(true);
        assert!(t.on_menu(), "a hand override wins");
        t.disc_result = Some(Outcome::Running);
        t.include = Some(false);
        assert!(!t.on_menu());
        t.include = None;
        t.disc_similarity = Some(10);
        assert!(
            t.on_menu(),
            "a different picture from the tape is only a hint"
        );
        t.disc_similarity = Some(90);
        assert!(t.on_menu());
    }

    #[test]
    fn the_file_round_trips_and_bad_ones_are_refused() {
        let entries = [entry(
            "Zap (1983)(Acornsoft)/Zap (1983)(Acornsoft).uef",
            "ZAP",
        )];
        let c = scan("test", &entries, "Acornsoft", None);
        let dir = std::env::temp_dir().join(format!("electron-menu-cat-{}", std::process::id()));
        let path = dir.join("nested").join("c.json");
        c.save(&path).unwrap();
        assert_eq!(Catalogue::load(&path).unwrap(), c);
        std::fs::write(&path, "{ nope").unwrap();
        assert!(Catalogue::load(&path).is_err());
        std::fs::write(&path, r#"{"version": 99, "titles": []}"#).unwrap();
        assert!(Catalogue::load(&path).unwrap_err().contains("version 99"));
        assert!(Catalogue::load(&dir.join("missing.json")).is_err());
    }

    #[test]
    fn a_file_that_is_not_a_uef_is_recorded_with_a_problem() {
        let bad = Entry {
            path: "Bad (1983)(Acornsoft)/Bad (1983)(Acornsoft).uef".into(),
            bytes: b"junk".to_vec(),
        };
        let c = scan("test", &[bad], "Acornsoft", None);
        assert!(c.titles[0].start.is_none());
        assert!(c.titles[0].problems[0].contains("UEF"));
    }

    fn disc(path: &str) -> Entry {
        Entry {
            path: path.to_string(),
            bytes: vec![0; 10],
        }
    }

    #[test]
    fn bad_dumps_are_left_out_of_tapes_and_discs() {
        let tapes = [
            entry("Good (1983)(Acornsoft)/Good (1983)(Acornsoft).uef", "A"),
            entry("Bad (1983)(Acornsoft)[b]/Bad (1983)(Acornsoft)[b].uef", "B"),
        ];
        let c = scan("t", &tapes, "Acornsoft", None);
        assert_eq!(c.titles.len(), 1);
        assert_eq!(c.titles[0].title, "Good");
        let discs = [
            disc("Good (1983)(Acornsoft)/Good (1983)(Acornsoft).ssd"),
            disc("Bad (1983)(Acornsoft)[b]/Bad (1983)(Acornsoft)[b].ssd"),
        ];
        assert_eq!(scan_discs(&discs, "Acornsoft", &[]).len(), 1);
    }

    #[test]
    fn a_game_has_the_same_key_on_tape_and_disc() {
        assert_eq!(game_key("Acornsoft Meteors"), "meteors");
        assert_eq!(game_key("Electron Meteors"), "meteors");
        assert_eq!(game_key("Meteors"), "meteors");
        assert_eq!(game_key("Planetoid"), "planetoid");
        assert_eq!(game_key("The Network"), "thenetwork");
        assert_eq!(game_key("Acornsoft"), "acornsoft", "nothing left: keep it");
    }

    #[test]
    fn disc_images_by_a_company_are_found_and_a_set_of_discs_is_left_out() {
        let entries = [
            disc("Zap (1983)(Acornsoft)/Zap (1983)(Acornsoft).ssd"),
            disc("Zap (1983)(Acornsoft)[h]/Zap (1983)(Acornsoft)[h].ssd"),
            disc(
                "Big (1988)(Acornsoft - X)(Disk 1 of 2)/Big (1988)(Acornsoft - X)(Disk 1 of 2).ssd",
            ),
            disc("Other (1983)(Icon)/Other (1983)(Icon).ssd"),
        ];
        let found = scan_discs(&entries, "Acornsoft", &[]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "acornsoft/zap");
        assert!(
            found[0]
                .entry
                .as_deref()
                .unwrap()
                .contains("Zap (1983)(Acornsoft).ssd"),
            "the plain copy"
        );
        // Results and hand-written fields are kept for the same image.
        let mut earlier = found.clone();
        earlier[0].disc_result = Some(Outcome::Running);
        earlier[0].notes = "good".into();
        let again = scan_discs(&entries, "Acornsoft", &earlier);
        assert_eq!(again[0].disc_result, Some(Outcome::Running));
        assert_eq!(again[0].notes, "good");
    }

    #[test]
    fn a_disc_that_runs_is_used_instead_of_the_tape_of_the_same_game() {
        let tape = |name: &str| {
            let path = format!("{name} (1983)(Acornsoft)/{name} (1983)(Acornsoft).uef");
            entry(&path, "X")
        };
        let mut c = scan(
            "t",
            &[tape("Acornsoft Meteors"), tape("Planetoid")],
            "Acornsoft",
            None,
        );
        for t in &mut c.titles {
            t.disc_result = Some(Outcome::Running);
        }
        let entries = [
            disc("Electron Meteors (1983)(Acornsoft)/Electron Meteors (1983)(Acornsoft).ssd"),
            disc("Planetoid (1984)(Acornsoft)/Planetoid (1984)(Acornsoft).ssd"),
        ];
        c.merge_company_discs("Acornsoft", scan_discs(&entries, "Acornsoft", &[]));
        let (tapes, discs) = c.menu_selection();
        assert_eq!(
            (tapes.len(), discs.len()),
            (2, 0),
            "an untried disc is not used"
        );
        c.discs[0].disc_result = Some(Outcome::Running); // Electron Meteors runs
        c.discs[1].disc_result = Some(Outcome::Stopped("Bad".into())); // Planetoid does not
        let (tapes, discs) = c.menu_selection();
        assert_eq!(discs.len(), 1);
        assert_eq!(discs[0].title, "Electron Meteors");
        assert_eq!(tapes.len(), 1, "the Meteors tape gives way to its disc");
        assert_eq!(tapes[0].title, "Planetoid", "a disc that failed does not");
        // A hand-written include decides.
        c.discs[1].include = Some(true);
        assert_eq!(c.menu_selection().1.len(), 2);
        // A disc given by address (put there by hand) is trusted.
        let by_hand = DiscTitle {
            entry: None,
            disc_result: None,
            include: None,
            ..c.discs[0].clone()
        };
        assert!(by_hand.on_menu());
    }

    #[test]
    fn fingerprints_differ_for_different_bytes() {
        assert_ne!(fingerprint(b"a"), fingerprint(b"b"));
        assert_eq!(fingerprint(b"a"), fingerprint(b"a"));
        assert_eq!(fingerprint(b"").len(), 16);
    }
}
