use crate::ScanError;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

pub fn discover_qq_personal_emoji(root: &Path) -> Result<PathBuf, ScanError> {
    let mut matches = Vec::new();

    for entry in WalkDir::new(root).follow_links(false) {
        let entry = entry?;
        if entry.file_type().is_dir()
            && entry.file_name() == "Ori"
            && entry
                .path()
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|name| name == "personal_emoji")
        {
            matches.push(entry.into_path());
        }
    }

    match matches.as_slice() {
        [only] => Ok(only.clone()),
        many => Err(ScanError::AmbiguousQqRoots(many.len())),
    }
}
