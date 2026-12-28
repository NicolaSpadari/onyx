use std::{path::Path, process::Command};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalStatus {
    pub path: String,
    pub branch: String,
    pub ahead: u32,
    pub behind: u32,
    pub changes: usize,
}

/// State of the checkout named like the repository in `root`. Never touches the network.
pub fn status(root: &str, repo: &str) -> Option<LocalStatus> {
    let name = repo.rsplit('/').next()?;
    let root = match root.strip_prefix("~/") {
        Some(rest) => dirs::home_dir()?.join(rest),
        None => Path::new(root).to_path_buf(),
    };
    let path = root.join(name);
    let output = Command::new("/usr/bin/git")
        .arg("--no-optional-locks")
        .arg("-C")
        .arg(&path)
        .args(["status", "--porcelain=v2", "--branch"])
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    Some(LocalStatus {
        path: path.to_string_lossy().into_owned(),
        ..parse(&String::from_utf8_lossy(&output.stdout))
    })
}

fn parse(output: &str) -> LocalStatus {
    let mut status = LocalStatus::default();
    for line in output.lines() {
        if let Some(branch) = line.strip_prefix("# branch.head ") {
            status.branch = branch.to_string();
        } else if let Some(counts) = line.strip_prefix("# branch.ab +") {
            let (ahead, behind) = counts.split_once(" -").unwrap_or_default();
            status.ahead = ahead.parse().unwrap_or_default();
            status.behind = behind.parse().unwrap_or_default();
        } else if !line.starts_with('#') {
            status.changes += 1;
        }
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_reads_branch_distance_and_changes() {
        let status =
            parse("# branch.oid abc\n# branch.head main\n# branch.ab +1 -4\n1 .M a.rs\n? b.rs\n");
        assert_eq!(status.branch, "main");
        assert_eq!((status.ahead, status.behind, status.changes), (1, 4, 2));
    }
}
