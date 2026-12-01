//! Local git repository status via `git status --porcelain=v2 --branch`
//! (the documented machine-readable format). Read-only; never runs hooks.

use std::path::Path;
use std::time::Duration;

use novabar_core::DataError;
use serde::{Deserialize, Serialize};

use super::param;

const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GitStatus {
    pub repo: String,
    pub branch: String,
    pub detached: bool,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub staged: u32,
    pub modified: u32,
    pub untracked: u32,
    pub conflicts: u32,
}

/// Parse porcelain v2 output (newline-separated).
pub fn parse_porcelain_v2(out: &str) -> GitStatus {
    let mut s = GitStatus::default();
    for line in out.lines() {
        if let Some(h) = line.strip_prefix("# branch.head ") {
            s.detached = h == "(detached)";
            s.branch = h.to_owned();
        } else if let Some(u) = line.strip_prefix("# branch.upstream ") {
            s.upstream = Some(u.to_owned());
        } else if let Some(ab) = line.strip_prefix("# branch.ab ") {
            for part in ab.split_whitespace() {
                if let Some(n) = part.strip_prefix('+') {
                    s.ahead = n.parse().unwrap_or(0);
                } else if let Some(n) = part.strip_prefix('-') {
                    s.behind = n.parse().unwrap_or(0);
                }
            }
        } else if line.starts_with("1 ") || line.starts_with("2 ") {
            // "1 XY ...": X = index (staged), Y = worktree.
            let xy = line.as_bytes().get(2..4).unwrap_or(b"..");
            if xy[0] != b'.' {
                s.staged += 1;
            }
            if xy[1] != b'.' {
                s.modified += 1;
            }
        } else if line.starts_with("u ") {
            s.conflicts += 1;
        } else if line.starts_with("? ") {
            s.untracked += 1;
        }
    }
    s
}

pub async fn status(params: &serde_json::Value) -> Result<GitStatus, DataError> {
    let path = param(params, "path").ok_or_else(|| DataError::NotConfigured("Set a repository folder in Customize".into()))?;
    let dir = Path::new(path);
    if !dir.is_absolute() || !dir.is_dir() {
        return Err(DataError::NotConfigured("Folder not found (use a full path)".into()));
    }
    let mut cmd = tokio::process::Command::new("git");
    cmd.arg("-C")
        .arg(dir)
        // Never let a repository's config run programs (fsmonitor, pagers).
        .args(["-c", "core.fsmonitor=false", "-c", "core.pager=cat", "--no-optional-locks"])
        .args(["status", "--porcelain=v2", "--branch", "--untracked-files=normal"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        // CREATE_NO_WINDOW: a GUI app must not flash a console window.
        cmd.creation_flags(0x0800_0000);
    }
    let out = match tokio::time::timeout(TIMEOUT, cmd.output()).await {
        Err(_) => return Err(DataError::Unavailable("git timed out".into())),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(DataError::NotConfigured("Git is not installed".into()))
        }
        Ok(Err(e)) => return Err(DataError::Unavailable(e.to_string())),
        Ok(Ok(o)) => o,
    };
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(if err.contains("not a git repository") {
            DataError::NotConfigured("Not a git repository".into())
        } else if err.contains("dubious ownership") {
            DataError::NotConfigured("Git refuses this folder (safe.directory)".into())
        } else {
            DataError::Unavailable(err.lines().next().unwrap_or("git failed").chars().take(80).collect())
        });
    }
    let mut s = parse_porcelain_v2(&String::from_utf8_lossy(&out.stdout));
    s.repo = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_owned());
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain() {
        let out = "# branch.oid 1234\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +2 -1\n\
                   1 M. N... 100644 100644 100644 a b src/a.rs\n1 .M N... 100644 100644 100644 a b src/b.rs\n\
                   2 RM N... 100644 100644 100644 a b R100 new.rs\told.rs\nu UU N... 1 2 3 4 a b c conflict.rs\n? notes.txt\n? tmp/\n";
        let s = parse_porcelain_v2(out);
        assert_eq!(s.branch, "main");
        assert_eq!(s.upstream.as_deref(), Some("origin/main"));
        assert_eq!((s.ahead, s.behind), (2, 1));
        assert_eq!((s.staged, s.modified, s.untracked, s.conflicts), (2, 2, 2, 1));
        assert!(parse_porcelain_v2("# branch.head (detached)\n").detached);
    }

    #[tokio::test]
    async fn real_git_on_temp_repo() {
        if std::process::Command::new("git").arg("--version").output().is_err() {
            return; // git not installed on this host
        }
        let dir = std::env::temp_dir().join(format!("novabar-git-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let git = |args: &[&str]| std::process::Command::new("git").arg("-C").arg(&dir).args(args).output().unwrap();
        git(&["init", "-q", "-b", "trunk"]);
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        let s = status(&serde_json::json!({"path": dir.to_string_lossy()})).await.unwrap();
        assert_eq!((s.branch.as_str(), s.untracked), ("trunk", 1));
        git(&["add", "a.txt"]);
        assert_eq!(status(&serde_json::json!({"path": dir.to_string_lossy()})).await.unwrap().staged, 1);
        std::fs::remove_dir_all(dir.join(".git")).unwrap();
        let e = status(&serde_json::json!({"path": dir.to_string_lossy()})).await.unwrap_err();
        assert!(matches!(e, DataError::NotConfigured(_)), "{e:?}");
        std::fs::remove_dir_all(&dir).ok();
        assert!(matches!(status(&serde_json::json!({"path": "relative/path"})).await, Err(DataError::NotConfigured(_))));
    }
}
