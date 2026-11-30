//! `electron-rs --archive`: get the collection once, build an SD card from it
//! with the menu on it, and hand back the card's file.
//!
//! The catalogue (which titles to put on the card, and how each starts) is
//! compiled in, so nothing but the archive itself is downloaded. The card is
//! built once; after that it is the user's file, written in place by the
//! emulator (saved games and all), so it is never rebuilt over their changes.

use super::build::{self, Placed};
use super::catalogue::{Catalogue, Title};
use super::convert::{self, Conversion};
use super::source::{self, Entry};
use crate::machine::mmb::Mmb;
use crate::machine::tape::TapeImage;
use std::path::{Path, PathBuf};

/// The catalogue made by `electron-menu`, compiled in.
pub const CATALOGUE: &str = include_str!("../../catalogue/acornsoft.json");

/// The card's file name in the cache folder.
pub const CARD_FILE: &str = "acornsoft.mmb";

/// The titles on the menu, with the files to put on their discs.
pub fn conversions<'a>(
    catalogue: &'a Catalogue,
    entries: &[Entry],
) -> Result<Vec<(&'a Title, Conversion)>, String> {
    let mut out = Vec::new();
    for title in catalogue.titles.iter().filter(|t| t.on_menu()) {
        let entry = entries
            .iter()
            .find(|e| e.path == title.source.entry)
            .ok_or(format!("{} is not in the archive", title.source.entry))?;
        let tape = TapeImage::from_uef(&entry.bytes)?;
        out.push((title, convert::convert(&tape.files())));
    }
    Ok(out)
}

/// An SD card image of the catalogue's menu titles.
pub fn build_card(
    catalogue: &Catalogue,
    entries: &[Entry],
    name: &str,
) -> Result<(Mmb, usize), String> {
    let converted = conversions(catalogue, entries)?;
    let items: Vec<_> = converted.iter().map(|(t, c)| (*t, c)).collect();
    let placed: Vec<Placed> = build::layout_card(&items);
    Ok((build::build_mmb(&placed, name)?, placed.len()))
}

/// Make sure the card exists in `cache`, downloading the archive and building it
/// if it does not, and return its path. `say` is told what is happening (the
/// download takes a few seconds).
pub fn prepare(cache: &Path, rebuild: bool, say: &dyn Fn(&str)) -> Result<PathBuf, String> {
    let card = cache.join(CARD_FILE);
    if card.exists() && rebuild {
        // Keep the old card (it may hold saved games) rather than overwrite it.
        let old = card.with_extension("mmb.old");
        std::fs::rename(&card, &old).map_err(|e| format!("{}: {e}", old.display()))?;
        say(&format!("the old card is now {}", old.display()));
    }
    if card.exists() {
        return Ok(card);
    }
    let zip = cache.join(source::TOSEC_GAMES_FILE);
    if !zip.exists() {
        say("downloading the Acorn Electron tape collection (10 MB, once)...");
    }
    source::download(source::TOSEC_GAMES_URL, &zip)?;
    say("building the SD card...");
    let catalogue: Catalogue =
        serde_json::from_str(CATALOGUE).map_err(|e| format!("the built-in catalogue: {e}"))?;
    let entries = source::read_uefs(&zip)?;
    let (mmb, count) = build_card(&catalogue, &entries, "ACORNSOFT")?;
    let partial = card.with_extension("part");
    std::fs::write(&partial, mmb.to_bytes()).map_err(|e| format!("{}: {e}", partial.display()))?;
    std::fs::rename(&partial, &card).map_err(|e| format!("{}: {e}", card.display()))?;
    say(&format!("{count} titles on {}", card.display()));
    Ok(card)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_catalogue_is_readable_and_has_titles_for_the_menu() {
        let c: Catalogue = serde_json::from_str(CATALOGUE).unwrap();
        assert_eq!(c.version, super::super::catalogue::VERSION);
        assert!(c.titles.len() > 40);
        assert!(c.titles.iter().filter(|t| t.on_menu()).count() >= 10);
    }

    #[test]
    fn an_existing_card_is_used_as_it_is() {
        let dir = std::env::temp_dir().join(format!("electron-archive-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(CARD_FILE), b"mine").unwrap();
        let path = prepare(&dir, false, &|_| {
            panic!("nothing to say: it is already built")
        })
        .unwrap();
        assert_eq!(
            std::fs::read(path).unwrap(),
            b"mine",
            "never rebuilt over the user's card"
        );
    }

    #[test]
    fn a_missing_title_in_the_archive_is_an_error() {
        let c: Catalogue = serde_json::from_str(CATALOGUE).unwrap();
        let err = build_card(&c, &[], "X").unwrap_err();
        assert!(err.contains("not in the archive"), "{err}");
    }
}
