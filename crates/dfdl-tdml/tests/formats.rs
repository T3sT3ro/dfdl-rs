//! Runs the tests of the schemas in `formats/`.

use dfdl_tdml::run::{Listing, find_files, write_results};
use dfdl_tdml::{Profile, Rules, Runner};
use std::path::{Path, PathBuf};

fn formats() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../formats").canonicalize().unwrap()
}

fn subdirectories(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_dir()).collect()
}

#[test]
fn all_tests_pass_with_every_profile() {
    let files = find_files(&formats()).unwrap();
    for &profile in Profile::ALL {
        let done = Runner::new(vec![]).with_rules(Rules::profile(profile)).run_files(&files, &|_| true);
        let mut text = Vec::new();
        let listing = Listing { failing: true, passing: false, wording: false };
        let totals = write_results(&mut text, &done, listing).unwrap();
        let ok = totals.passed > 0 && totals.failed + totals.skipped + totals.unloaded == 0;
        assert!(ok, "profile {profile}:\n{}", String::from_utf8_lossy(&text));
    }
}

#[test]
fn every_format_has_a_schema_and_tests() {
    for format in subdirectories(&formats()).iter().flat_map(|category| subdirectories(category)) {
        let name = format.file_name().unwrap().to_string_lossy();
        for file in [format!("{name}.dfdl.xsd"), format!("{name}.tdml")] {
            assert!(format.join(&file).is_file(), "{} has no {file}", format.display());
        }
    }
}
