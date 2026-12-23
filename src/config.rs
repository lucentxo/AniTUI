//! User settings and the AniList token, in `$XDG_CONFIG_HOME/nyaaminal/config.json`.

use anyhow::{Context, Result};
use serde_json::{Map, Value};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

/// The default has no path and never touches the disk.
#[derive(Default)]
pub struct Config {
    path: Option<PathBuf>,
    values: Map<String, Value>,
}

impl Config {
    pub fn load() -> Result<Self> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))
            .context("HOME is not set, so there is nowhere to keep settings")?;
        Self::at(base.join("nyaaminal/config.json"))
    }

    fn at(path: PathBuf) -> Result<Self> {
        Ok(Self { values: read(&path)?, path: Some(path) })
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        self.values.get(key)?.as_str().filter(|value| !value.is_empty())
    }

    pub fn flag(&self, key: &str) -> bool {
        self.values.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    /// Stores one setting; `Value::Null` removes it.
    pub fn set(&mut self, key: &str, value: Value) -> Result<()> {
        // Start from the file, so a `--login` made while the TUI is open is not overwritten.
        if let Some(path) = &self.path {
            self.values = read(path)?;
        }
        if value.is_null() {
            self.values.remove(key);
        } else {
            self.values.insert(key.to_owned(), value);
        }
        let Some(path) = &self.path else { return Ok(()) };
        // Write through a symlinked config instead of replacing the link.
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
        let directory = path.parent().context("Settings path has no directory")?;
        std::fs::create_dir_all(directory)?;
        // Temporary files are created with mode 0600, which the token needs.
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        file.write_all(&serde_json::to_vec_pretty(&self.values)?)?;
        file.persist(&path).with_context(|| format!("Could not save {}", path.display()))?;
        Ok(())
    }
}

fn read(path: &Path) -> Result<Map<String, Value>> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .with_context(|| format!("{} is not valid; fix or delete it", path.display())),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Map::new()),
        Err(error) => Err(error).with_context(|| format!("Could not read {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn saves_privately_and_keeps_changes_made_by_another_process() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("nyaaminal/config.json");
        let mut open = Config::at(path.clone()).unwrap();
        Config::at(path.clone()).unwrap().set("anilist_token", "secret".into()).unwrap();
        open.set("discord", true.into()).unwrap();
        let saved = Config::at(path.clone()).unwrap();
        assert_eq!(saved.text("anilist_token"), Some("secret"));
        assert!(saved.flag("discord"));
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);

        std::fs::write(&path, "{broken").unwrap();
        assert!(open.set("discord", false.into()).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{broken");
    }
}
