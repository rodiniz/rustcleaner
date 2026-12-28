use anyhow::Result;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Clone, Debug)]
pub struct LargeFile {
    pub path: PathBuf,
    pub size: u64,
    pub selected: bool,
}

pub fn scan_large_files(root: &Path, minimum_bytes: u64) -> Result<Vec<LargeFile>> {
    anyhow::ensure!(
        root.is_dir(),
        "The selected folder does not exist or is not a directory."
    );

    let mut files = Vec::new();
    const MAX_FILES: usize = 100_000;

    for entry in WalkDir::new(root)
        .follow_links(false)
        .max_depth(30)
        .into_iter()
        .filter_map(std::result::Result::ok)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.len() >= minimum_bytes {
            files.push(LargeFile {
                path: entry.path().to_path_buf(),
                size: metadata.len(),
                selected: false,
            });
        }
        if files.len() >= MAX_FILES {
            break;
        }
    }

    files.sort_by(|a, b| b.size.cmp(&a.size));
    Ok(files)
}
