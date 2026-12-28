use anyhow::Result;
use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use walkdir::WalkDir;

#[derive(Clone, Debug)]
pub struct CleanItem {
    pub path: PathBuf,
    pub category: String,
    pub size: u64,
    pub selected: bool,
}

#[derive(Clone)]
struct CleanTarget {
    root: PathBuf,
    category: String,
    file_prefix: Option<String>,
    file_suffix: Option<String>,
}

impl CleanTarget {
    fn directory(root: PathBuf, category: &str) -> Self {
        Self {
            root,
            category: category.to_owned(),
            file_prefix: None,
            file_suffix: None,
        }
    }

    fn matching_files(root: PathBuf, category: &str, prefix: &str, suffix: &str) -> Self {
        Self {
            root,
            category: category.to_owned(),
            file_prefix: Some(prefix.to_owned()),
            file_suffix: Some(suffix.to_owned()),
        }
    }

    fn matches(&self, path: &Path) -> bool {
        let Some(name) = path.file_name().and_then(|v| v.to_str()) else {
            return false;
        };
        match (&self.file_prefix, &self.file_suffix) {
            (Some(prefix), Some(suffix)) => {
                name.to_ascii_lowercase()
                    .starts_with(&prefix.to_ascii_lowercase())
                    && name
                        .to_ascii_lowercase()
                        .ends_with(&suffix.to_ascii_lowercase())
            }
            _ => true,
        }
    }
}

/// Finds files only in a fixed set of temporary/cache locations.
/// Files modified during the last 24 hours are skipped to reduce the chance of
/// interfering with currently active applications or installers.
pub fn scan_cleanable_files(mut on_batch: impl FnMut(&[CleanItem])) -> Result<usize> {
    let targets = build_targets();
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(24 * 60 * 60))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let mut items = Vec::new();
    let mut total_count: usize = 0;
    const BATCH_SIZE: usize = 256;

    for target in targets {
        if !target.root.is_dir() {
            continue;
        }

        for entry in WalkDir::new(&target.root)
            .follow_links(false)
            .max_depth(20)
            .into_iter()
            .filter_map(std::result::Result::ok)
        {
            if !entry.file_type().is_file() || !target.matches(entry.path()) {
                continue;
            }

            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            let Ok(modified) = metadata.modified() else {
                continue;
            };
            if modified > cutoff {
                continue;
            }

            items.push(CleanItem {
                path: entry.path().to_path_buf(),
                category: target.category.clone(),
                size: metadata.len(),
                selected: true,
            });

            if items.len() >= BATCH_SIZE {
                total_count += items.len();
                on_batch(&items);
                items.clear();
            }
        }
    }

    if !items.is_empty() {
        total_count += items.len();
        on_batch(&items);
    }

    Ok(total_count)
}

fn build_targets() -> Vec<CleanTarget> {
    let mut targets = Vec::new();

    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        targets.push(CleanTarget::directory(
            local.join("Temp"),
            "User temporary files",
        ));
        for (vendor, label) in [
            ("Microsoft/Edge/User Data/Default", "Microsoft Edge cache"),
            ("Google/Chrome/User Data/Default", "Google Chrome cache"),
        ] {
            let profile = local.join(vendor);
            for cache_dir in ["Cache/Cache_Data", "Code Cache", "GPUCache"] {
                targets.push(CleanTarget::directory(profile.join(cache_dir), label));
            }
        }

        let firefox_profiles = local.join("Mozilla/Firefox/Profiles");
        if let Ok(profiles) = std::fs::read_dir(firefox_profiles) {
            for profile in profiles.flatten() {
                targets.push(CleanTarget::directory(
                    profile.path().join("cache2"),
                    "Mozilla Firefox cache",
                ));
            }
        }
    }

    if let Some(windows) = std::env::var_os("WINDIR").map(PathBuf::from) {
        targets.push(CleanTarget::directory(
            windows.join("Temp"),
            "Windows temporary files",
        ));
    }

    // Thumbnail cache is a shared Explorer folder. Restrict matching to the
    // documented thumbnail-cache filename pattern rather than scanning all files.
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        let explorer = local.join("Microsoft/Windows/Explorer");
        targets.push(CleanTarget::matching_files(
            explorer,
            "Windows thumbnail cache",
            "thumbcache_",
            ".db",
        ));
    }

    targets
}
