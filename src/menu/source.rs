//! Getting the archive: the Internet Archive's "Acorn Electron TOSEC" collection
//! of games on tape (`Acorn Electron - Games - [UEF].zip`, about 10 MB). It is
//! downloaded once into a cache folder and read from there ever after.

use std::io::Read;
use std::path::{Path, PathBuf};

/// The collection's page: <https://archive.org/details/acorn-electron-games-uef>.
pub const TOSEC_GAMES_URL: &str = "https://archive.org/download/acorn-electron-games-uef/Acorn%20Electron%20-%20Games%20-%20%5BUEF%5D.zip";
/// What the downloaded file is called in the cache.
pub const TOSEC_GAMES_FILE: &str = "tosec-electron-games-uef.zip";
/// The same collection's disc images (1.7 MB).
pub const TOSEC_DISCS_URL: &str = "https://archive.org/download/acorn-electron-games-uef/Acorn%20Electron%20-%20Games%20-%20%5BSSD%5D.zip";
pub const TOSEC_DISCS_FILE: &str = "tosec-electron-games-ssd.zip";

/// Download `url` to `dest` unless it is already there. The file is written
/// under a temporary name and renamed, so an interrupted download leaves nothing
/// that looks complete.
pub fn download(url: &str, dest: &Path) -> Result<(), String> {
    if dest.exists() {
        return Ok(());
    }
    if let Some(folder) = dest.parent() {
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    let response = ureq::get(url)
        .header(
            "User-Agent",
            "electron-menu (github.com/harrowm/electron-rs)",
        )
        .call()
        .map_err(|e| format!("{url}: {e}"))?;
    let partial = dest.with_extension("part");
    let mut file =
        std::fs::File::create(&partial).map_err(|e| format!("{}: {e}", partial.display()))?;
    let mut body = response.into_body().into_reader();
    std::io::copy(&mut body, &mut file).map_err(|e| format!("{url}: {e}"))?;
    drop(file);
    std::fs::rename(&partial, dest).map_err(|e| format!("{}: {e}", dest.display()))
}

/// Where the cache is: `--cache` if given, else `~/.cache/electron-menu`.
pub fn cache_folder(chosen: Option<&Path>) -> PathBuf {
    if let Some(folder) = chosen {
        return folder.to_path_buf();
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join(".cache").join("electron-menu")
}

/// One `.uef` file out of a zip.
#[derive(Clone, Debug)]
pub struct Entry {
    /// The path inside the zip.
    pub path: String,
    pub bytes: Vec<u8>,
}

/// All the `.uef` files in a zip, in the order they are stored.
pub fn read_uefs(zip_path: &Path) -> Result<Vec<Entry>, String> {
    read_files(zip_path, ".uef")
}

/// All the `.ssd` disc images in a zip.
pub fn read_ssds(zip_path: &Path) -> Result<Vec<Entry>, String> {
    read_files(zip_path, ".ssd")
}

/// The files in a zip whose names end in `extension` (any case).
pub fn read_files(zip_path: &Path, extension: &str) -> Result<Vec<Entry>, String> {
    let file = std::fs::File::open(zip_path).map_err(|e| format!("{}: {e}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("not a zip file: {e}"))?;
    let mut entries = Vec::new();
    for i in 0..archive.len() {
        let mut member = archive.by_index(i).map_err(|e| e.to_string())?;
        let path = member.name().to_string();
        if member.is_dir() || !path.to_ascii_lowercase().ends_with(extension) {
            continue;
        }
        let mut bytes = Vec::with_capacity(member.size() as usize);
        member
            .read_to_end(&mut bytes)
            .map_err(|e| format!("{path}: {e}"))?;
        entries.push(Entry { path, bytes });
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("electron-menu-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn only_the_uef_files_in_a_zip_are_read() {
        let path = temp("reads.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("a (1983)(X)/a (1983)(X).uef", options)
            .unwrap();
        zip.write_all(b"one").unwrap();
        zip.start_file("a (1983)(X)/notes.txt", options).unwrap();
        zip.write_all(b"text").unwrap();
        zip.start_file("B (1984)(Y).UEF", options).unwrap();
        zip.write_all(b"two").unwrap();
        zip.finish().unwrap();
        let entries = read_uefs(&path).unwrap();
        let names: Vec<_> = entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(names, ["a (1983)(X)/a (1983)(X).uef", "B (1984)(Y).UEF"]);
        assert_eq!(entries[0].bytes, b"one");
    }

    #[test]
    fn a_missing_or_bad_zip_is_an_error_not_a_panic() {
        assert!(read_uefs(Path::new("/no/such/file.zip")).is_err());
        let path = temp("bad.zip");
        std::fs::write(&path, b"not a zip").unwrap();
        assert!(read_uefs(&path).unwrap_err().contains("not a zip"));
    }

    #[test]
    fn a_file_already_in_the_cache_is_not_downloaded_again() {
        let path = temp("cached.zip");
        std::fs::write(&path, b"x").unwrap();
        // The address is nonsense: if it were fetched this would fail.
        download("http://invalid.invalid/none", &path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"x");
    }

    #[test]
    fn the_cache_folder_is_the_chosen_one_or_under_home() {
        assert_eq!(cache_folder(Some(Path::new("/x"))), PathBuf::from("/x"));
        assert!(cache_folder(None).ends_with(".cache/electron-menu"));
    }
}
