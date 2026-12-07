//! Where the app keeps its files: on disk, beside where it was started.

use std::path::Path;

pub fn read(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| e.to_string())
}

/// Write a file, making its directory if need be, and say where it went.
pub fn write(path: &str, text: &str) -> Result<String, String> {
    if let Some(dir) = Path::new(path)
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
    {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, text).map_err(|e| e.to_string())?;
    Ok(path.to_owned())
}

/// Every `.json` file in a directory, by name, sorted so the same directory
/// reads the same way twice.
pub fn read_json_dir(dir: &str) -> Vec<(String, Result<String, String>)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<_> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            (
                path.display().to_string(),
                std::fs::read_to_string(&path).map_err(|e| e.to_string()),
            )
        })
        .collect()
}
