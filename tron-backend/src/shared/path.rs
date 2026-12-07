use std::{
    io,
    path::{Path, PathBuf},
};

/// Canonicalize `path` while stripping redundant Windows `\\?\` / `\\?\UNC\`
/// verbatim prefixes whenever the simplified path is valid.
///
/// On macOS and Linux this delegates directly to `std::fs::canonicalize`.
pub fn canonicalize(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    dunce::canonicalize(path)
}
