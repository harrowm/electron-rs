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
}

impl Title {
    /// Does it go on the menu? A hand-written `include` decides; otherwise the
    /// disc must have run and have ended up looking like the tape.
    pub fn on_menu(&self) -> bool {
        self.include.unwrap_or_else(|| {
            self.disc_result.as_ref().is_some_and(|r| r.is_ok())
                && self.disc_similarity.is_none_or(|s| s >= MIN_SIMILARITY)
        })
    }
}

/// A game published as a disc image that boots itself, put on the card as it is
/// (it is fetched once from `url`, not made from a tape).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscTitle {
    pub id: String,
    pub title: String,
    pub year: String,
    pub publishers: Vec<String>,
    /// Where the `.ssd` comes from.
    pub url: String,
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

impl Catalogue {
    /// Replace this catalogue's titles for `company` (those whose id starts with the
    /// company's slug) with `fresh`, keeping every other company's, in title order.
    pub fn merge_company(&mut self, company: &str, fresh: Catalogue) {
        let prefix = format!("{}/", slug(company));
        self.titles.retain(|t| !t.id.starts_with(&prefix));
        self.titles.extend(fresh.titles);
        self.titles.sort_by_key(|t| t.title.to_lowercase());
        for d in fresh.discs {
            if !self.discs.iter().any(|x| x.id == d.id) {
                self.discs.push(d);
            }
        }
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
        if !name.published_by(company) {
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
                let c = convert::convert(&files);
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
        assert_eq!(ids, ["acornsoft/coop", "acornsoft/zap"]);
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
        assert!(!t.on_menu());
        t.include = Some(true);
        assert!(t.on_menu(), "a hand override wins");
        t.disc_result = Some(Outcome::Running);
        t.include = Some(false);
        assert!(!t.on_menu());
        t.include = None;
        t.disc_similarity = Some(10);
        assert!(
            !t.on_menu(),
            "ran, but ended up somewhere else than the tape"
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

    #[test]
    fn fingerprints_differ_for_different_bytes() {
        assert_ne!(fingerprint(b"a"), fingerprint(b"b"));
        assert_eq!(fingerprint(b"a"), fingerprint(b"a"));
        assert_eq!(fingerprint(b"").len(), 16);
    }
}
