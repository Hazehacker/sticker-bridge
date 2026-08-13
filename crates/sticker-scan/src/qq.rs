use crate::ScanError;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

fn has_qq_personal_emoji_suffix(path: &Path) -> bool {
    let Some(personal_emoji) = path.parent() else {
        return false;
    };
    let Some(emoji) = personal_emoji.parent() else {
        return false;
    };
    let Some(nt_data) = emoji.parent() else {
        return false;
    };

    personal_emoji
        .file_name()
        .is_some_and(|name| name == "personal_emoji")
        && emoji.file_name().is_some_and(|name| name == "Emoji")
        && nt_data.file_name().is_some_and(|name| name == "nt_data")
}

pub fn discover_qq_personal_emoji(root: &Path) -> Result<PathBuf, ScanError> {
    let mut matches = Vec::new();

    for entry in WalkDir::new(root).follow_links(false) {
        let entry = entry?;
        if entry.file_type().is_dir()
            && entry.file_name() == "Ori"
            && has_qq_personal_emoji_suffix(entry.path())
        {
            matches.push(entry.into_path());
        }
    }

    match matches.as_slice() {
        [only] => Ok(only.clone()),
        many => Err(ScanError::AmbiguousQqRoots(many.len())),
    }
}
