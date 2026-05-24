use chrono::Local;
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

pub struct Checkpoint {
    state_path: PathBuf,
    merged: HashSet<(String, String)>,
}

impl Checkpoint {
    pub fn load(workspace: &Path) -> Self {
        let state_path = workspace.join(".aospmerge_state");
        let mut merged = HashSet::new();

        if let Ok(file) = File::open(&state_path) {
            for line in BufReader::new(file).lines().map_while(Result::ok) {
                let parts: Vec<&str> = line.splitn(3, '|').collect();
                if parts.len() == 3 && parts[0] == "MERGED" {
                    merged.insert((parts[1].to_string(), parts[2].to_string()));
                }
            }
        }

        Checkpoint { state_path, merged }
    }

    pub fn is_merged(&self, path: &str, tag: &str) -> bool {
        self.merged.contains(&(path.to_string(), tag.to_string()))
    }

    pub fn record(&self, path: &str, tag: &str, status: &str) {
        let needs_header = !self.state_path.exists();
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.state_path)
            .expect("failed to open state file");

        if needs_header {
            writeln!(
                file,
                "# aospmerge state - do not edit manually\n# Generated: {}",
                Local::now().format("%Y-%m-%d %H:%M:%S")
            )
            .ok();
        }

        writeln!(file, "{}|{}|{}", status, path, tag).ok();
    }
}
