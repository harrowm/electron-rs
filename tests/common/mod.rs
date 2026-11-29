//! Helpers shared by the integration tests.
#![allow(dead_code)] // each test file uses a different subset

use std::path::{Path, PathBuf};

pub const ROM_DIR: &str = "roms";
pub const TESTDATA_DIR: &str = "testdata";

/// Say a test could not run because some data it needs is missing, and let it
/// pass, so the suite works on a machine without the downloaded test data. On a
/// continuous-integration server set `REQUIRE_TEST_DATA=1`: then a missing file
/// is a failure, so a green result always means the tests ran.
pub fn skipped(reason: impl std::fmt::Display) {
    assert!(
        std::env::var_os("REQUIRE_TEST_DATA").is_none(),
        "test data missing, and REQUIRE_TEST_DATA is set: {reason}"
    );
    eprintln!("SKIPPED: {reason}");
}

/// A file under `testdata/`, or `None` (after calling [`skipped`]) if absent.
pub fn testdata(relative: &str) -> Option<PathBuf> {
    let path = Path::new(TESTDATA_DIR).join(relative);
    if path.exists() {
        Some(path)
    } else {
        skipped(format!(
            "{} (run scripts/fetch_testdata.sh)",
            path.display()
        ));
        None
    }
}
