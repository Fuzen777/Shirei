//! The scripts Shirei Dev starts with. They only write to their own terminal, so nothing real runs by mistake.

use std::path::Path;
use std::{fs, io};

use crate::roots::add_root;
use crate::settings::SettingsStore;

const FOLDER: &str = "Samples";

const SCRIPTS: [(&str, &str); 5] = [
    (
        r"Quick\Say Hello.cmd",
        "@echo off\r\nrem Says hello and ends.\r\necho Hello from Shirei Dev.\r\n",
    ),
    (
        r"Quick\Fail on Purpose.cmd",
        "@echo off\r\nrem Ends with exit code 3, to see how a failed run looks.\r\necho Something went wrong.\r\nexit /b 3\r\n",
    ),
    (
        r"Longer\Ask a Question.cmd",
        "@echo off\r\nrem Waits for an answer, to see how a run that needs input looks.\r\nset /p name=What is your name? \r\necho Hello %name%.\r\n",
    ),
    (
        r"Longer\Count Down.ps1",
        "# Counts down for 20 seconds, to try stopping and restarting a run.\r\nforeach ($left in 20..1) { \"$left seconds left\"; Start-Sleep -Seconds 1 }\r\n'Done'\r\n",
    ),
    (
        r"Longer\Write a Lot.ps1",
        "# Writes 2,000 lines, to try scrolling and searching a terminal.\r\n1..2000 | ForEach-Object { \"Line $_\" }\r\n",
    ),
];

/// Writes the samples to the data folder and lists them, once: whoever removes them doesn't get them back.
pub fn add(settings: &SettingsStore, data_folder: &Path) -> io::Result<()> {
    let folder = data_folder.join(FOLDER);
    if folder.exists() {
        return Ok(());
    }
    for (name, text) in SCRIPTS {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap_or(&folder))?;
        fs::write(path, text)?;
    }
    add_root(settings, &folder).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roots::remove_root;

    #[test]
    fn samples_are_listed_once_and_stay_removed() {
        let data = tempfile::tempdir().unwrap();
        let settings = SettingsStore::open(data.path().join("settings.json")).unwrap();
        add(&settings, data.path()).unwrap();
        let roots = settings.get().roots;
        assert_eq!(roots.len(), 1);
        assert!(roots[0].path.join(SCRIPTS[0].0).is_file());

        remove_root(&settings, &roots[0].id).unwrap();
        add(&settings, data.path()).unwrap();
        assert!(settings.get().roots.is_empty());
    }
}
