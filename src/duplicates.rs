use anyhow::Result;
use blake3::Hasher;
use std::{
    collections::HashMap,
    fs::File,
    io::{BufReader, Read},
    path::{Path, PathBuf},
    time::SystemTime,
};
use walkdir::WalkDir;

#[derive(Clone, Debug)]
pub struct DuplicateFile {
    pub path: PathBuf,
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// Duplicate candidates start unselected; the user must explicitly mark files.
    pub selected: bool,
    pub is_reference: bool,
}

#[derive(Clone, Debug)]
pub struct DuplicateGroup {
    pub files: Vec<DuplicateFile>,
}

pub fn scan_duplicates(root: &Path) -> Result<Vec<DuplicateGroup>> {
    anyhow::ensure!(
        root.is_dir(),
        "The selected folder does not exist or is not a directory."
    );

    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    const MAX_FILES: usize = 100_000;
    let mut visited = 0usize;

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
        by_size
            .entry(metadata.len())
            .or_default()
            .push(entry.path().to_path_buf());
        visited += 1;
        if visited >= MAX_FILES {
            break;
        }
    }

    let mut groups = Vec::new();
    for (_size, paths) in by_size.into_iter().filter(|(_, paths)| paths.len() > 1) {
        let mut by_hash: HashMap<String, Vec<PathBuf>> = HashMap::new();
        for path in paths {
            if let Ok(hash) = hash_file(&path) {
                by_hash.entry(hash).or_default().push(path);
            }
        }

        for mut same_content in by_hash.into_values().filter(|paths| paths.len() > 1) {
            same_content.sort();
            let mut file_infos = Vec::new();
            for path in same_content {
                let Ok(metadata) = path.metadata() else {
                    continue;
                };
                let modified = metadata.modified().ok();
                file_infos.push((path, metadata.len(), modified));
            }
            file_infos.sort_by(|a, b| a.0.cmp(&b.0));
            let files = file_infos
                .into_iter()
                .enumerate()
                .map(|(index, (path, size, modified))| DuplicateFile {
                    path,
                    size,
                    modified,
                    selected: false,
                    is_reference: index == 0,
                })
                .collect();
            groups.push(DuplicateGroup { files });
        }
    }

    groups.sort_by(|a, b| {
        let a_size = a.files.first().map(|f| f.size).unwrap_or_default();
        let b_size = b.files.first().map(|f| f.size).unwrap_or_default();
        b_size.cmp(&a_size)
    });
    Ok(groups)
}

fn hash_file(path: &Path) -> Result<String> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    let mut hasher = Hasher::new();
    let mut buffer = [0u8; 64 * 1024];

    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }

    Ok(hasher.finalize().to_hex().to_string())
}
