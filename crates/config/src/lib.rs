//! glurmo's configuration directory and the RON files in it: the config file, and the themes, palettes
//! and layouts that add to the built-in ones or replace them by file name.

pub mod xdg;

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use ron::extensions::Extensions;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// The directory glurmo reads its configuration from: `$XDG_CONFIG_HOME/glurmo`, or
/// `~/.config/glurmo`.
///
/// # Errors
///
/// Fails when neither `XDG_CONFIG_HOME` nor `HOME` is set.
///
/// # Examples
///
/// ```
/// if let Ok(dir) = glurmo_config::dir() {
///     assert!(dir.ends_with("glurmo"));
/// }
/// ```
pub fn dir() -> Result<PathBuf> {
    Ok(xdg::config_home()?.join("glurmo"))
}

/// Parses RON with `implicit_some` on, so files can skip `Some(...)`.
///
/// # Errors
///
/// Fails when `text` does not parse as `T`.
///
/// # Examples
///
/// ```
/// let picked: Option<u8> = glurmo_config::from_ron("3").unwrap();
/// assert_eq!(picked, Some(3));
/// ```
pub fn from_ron<T: DeserializeOwned>(text: &str) -> Result<T> {
    Ok(ron::Options::default()
        .with_default_extension(Extensions::IMPLICIT_SOME)
        .from_str(text)?)
}

/// Writes `value` as pretty RON with struct names, the way the config files look.
///
/// # Errors
///
/// Fails when `value` cannot be written as RON.
///
/// # Examples
///
/// ```
/// use glurmo_model::layout::{Layout, Pane};
///
/// let layout = Layout { name: "bare".into(), root: Pane::Users };
/// let text = glurmo_config::to_ron(&layout).unwrap();
/// assert!(text.starts_with("Layout("));
/// assert_eq!(glurmo_config::from_ron::<Layout>(&text).unwrap(), layout);
/// ```
pub fn to_ron<T: Serialize>(value: &T) -> Result<String> {
    let pretty = ron::ser::PrettyConfig::new().struct_names(true);
    Ok(ron::ser::to_string_pretty(value, pretty)?)
}

/// The `*.ron` files in `dir`, or none when it does not exist.
///
/// # Examples
///
/// ```
/// use std::path::Path;
///
/// assert!(glurmo_config::ron_files(Path::new("/nonexistent")).is_empty());
/// ```
pub fn ron_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "ron"))
        .collect()
}

/// Each `*.ron` file in `dir`: its name without `.ron`, its path, and its contents parsed as `T`, or
/// why they could not be read.
///
/// # Examples
///
/// ```
/// use glurmo_model::layout::{Layout, Pane};
///
/// let dir = tempfile::tempdir().unwrap();
/// let layout = Layout { name: "bare".into(), root: Pane::Users };
/// glurmo_config::save(dir.path(), "bare", &layout).unwrap();
/// std::fs::write(dir.path().join("broken.ron"), "Layout(").unwrap();
/// let mut read = glurmo_config::read_files::<Layout>(dir.path());
/// read.sort_by(|a, b| a.0.cmp(&b.0));
/// assert_eq!(read[0].0, "bare");
/// assert_eq!(read[0].2.as_ref().unwrap(), &layout);
/// assert!(read[1].2.is_err(), "broken");
/// ```
pub fn read_files<T: DeserializeOwned>(dir: &Path) -> Vec<(String, PathBuf, Result<T>)> {
    ron_files(dir)
        .into_iter()
        .map(|path| {
            let name = path
                .file_stem()
                .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
            let value = fs::read_to_string(&path)
                .map_err(anyhow::Error::from)
                .and_then(|text| from_ron(&text));
            (name, path, value)
        })
        .collect()
}

/// Writes `value` as RON to `dir/name.ron`, making `dir` first, and gives back the file's path.
///
/// # Errors
///
/// Fails when `value` cannot be written as RON, or the directory or file cannot be written.
///
/// # Examples
///
/// ```
/// use glurmo_model::layout::{Layout, Pane};
///
/// let dir = tempfile::tempdir().unwrap();
/// let layouts = dir.path().join("layouts");
/// let layout = Layout { name: "bare".into(), root: Pane::Users };
/// let path = glurmo_config::save(&layouts, "bare", &layout).unwrap();
/// assert_eq!(path, layouts.join("bare.ron"));
/// ```
pub fn save<T: Serialize>(dir: &Path, name: &str, value: &T) -> Result<PathBuf> {
    fs::create_dir_all(dir).with_context(|| format!("cannot make {}", dir.display()))?;
    let path = dir.join(format!("{name}.ron"));
    fs::write(&path, to_ron(value)?).with_context(|| format!("cannot write {}", path.display()))?;
    Ok(path)
}
