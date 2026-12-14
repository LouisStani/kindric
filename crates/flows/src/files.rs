//! JSON files of the flows folder: written to a temporary file first and then renamed, so that a
//! crash never leaves half a file, and read with errors that name the file.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

pub(crate) fn failed(action: &str, path: &Path, error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!("cannot {action} {}: {error}", path.display()),
    )
}

/// The `.json` files of `dir`; none when it does not exist yet.
pub(crate) fn json_files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(failed("read", dir, error)),
    };
    let mut files = Vec::new();
    for entry in entries {
        let file = entry.map_err(|error| failed("read", dir, error))?.path();
        if file.extension().and_then(|extension| extension.to_str()) == Some("json") {
            files.push(file);
        }
    }
    files.sort();
    Ok(files)
}

pub(crate) fn read_json<T: DeserializeOwned>(file: &Path, what: &str) -> io::Result<T> {
    let text = fs::read_to_string(file).map_err(|error| failed("read", file, error))?;
    serde_json::from_str(&text).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not {what}: {error}", file.display()),
        )
    })
}

pub(crate) fn write_json<T: Serialize>(file: &Path, value: &T) -> io::Result<()> {
    let dir = file
        .parent()
        .ok_or_else(|| io::Error::other(format!("{} has no folder", file.display())))?;
    fs::create_dir_all(dir).map_err(|error| failed("create", dir, error))?;
    let text = serde_json::to_string_pretty(value).map_err(io::Error::other)?;
    let name = file
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let temporary = dir.join(format!(".{name}.tmp"));
    fs::write(&temporary, text).map_err(|error| failed("write", &temporary, error))?;
    fs::rename(&temporary, file).map_err(|error| failed("write", file, error))
}

pub(crate) fn remove(file: &Path) -> io::Result<()> {
    fs::remove_file(file).map_err(|error| failed("remove", file, error))
}
