use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub enum CloneState {
    /// Path does not exist.
    Missing,
    /// Existing clone whose origin is the expected fork URL.
    Existing,
    /// Path exists but is not a clone of the expected fork URL.
    WrongRemote(String),
}

/// Normalize a remote URL so `git@github.com:owner/repo.git` and
/// `https://github.com/owner/repo.git` compare equal.
pub fn normalize_remote(url: &str) -> String {
    let mut s = url.trim().trim_end_matches('/').to_string();
    if let Some(rest) = s.strip_prefix("git@github.com:") {
        s = format!("https://github.com/{rest}");
    } else if let Some(rest) = s.strip_prefix("ssh://git@github.com/") {
        s = format!("https://github.com/{rest}");
    }
    if !s.ends_with(".git") {
        s.push_str(".git");
    }
    s.to_ascii_lowercase()
}

pub fn inspect(dest: &Path, expected_url: &str) -> Result<CloneState, String> {
    if !dest.exists() {
        return Ok(CloneState::Missing);
    }
    let out = Command::new("git")
        .args(["-C", &dest.to_string_lossy(), "remote", "get-url", "origin"])
        .output()
        .map_err(|e| format!("failed to run git: {e}"))?;
    if !out.status.success() {
        return Ok(CloneState::WrongRemote("(no origin remote)".into()));
    }
    let remote = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if normalize_remote(&remote) == normalize_remote(expected_url) {
        Ok(CloneState::Existing)
    } else {
        Ok(CloneState::WrongRemote(remote))
    }
}

fn git_command_basic(username: &str, token: Option<&str>) -> Command {
    let mut cmd = Command::new("git");
    if let Some(token) = token.filter(|t| !t.is_empty()) {
        // Ephemeral Basic header. GitHub wants username `x-access-token`;
        // Gitea wants the account name. Never persisted in .git/config or
        // the remote URL.
        let cred = base64_encode(&format!("{username}:{token}"));
        cmd.arg("-c").arg(format!("http.extraHeader=Authorization: Basic {cred}"));
    }
    cmd
}

/// GitHub clone/pull: GitHub rejects `Bearer` for OAuth (`gho_`) tokens
/// on git HTTP, so use Basic with the `x-access-token` username.
fn git_command(token: Option<&str>) -> Command {
    git_command_basic("x-access-token", token)
}

/// Minimal standard base64 encoder (no external crate needed).
fn base64_encode(data: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = data.as_bytes();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0] as u32,
            *chunk.get(1).unwrap_or(&0) as u32,
            *chunk.get(2).unwrap_or(&0) as u32,
        ];
        let n = (b[0] << 16) | (b[1] << 8) | b[2];
        out.push(ALPHABET[(n >> 18) as usize & 0x3f] as char);
        out.push(ALPHABET[(n >> 12) as usize & 0x3f] as char);
        out.push(if chunk.len() > 1 { ALPHABET[(n >> 6) as usize & 0x3f] as char } else { '=' });
        out.push(if chunk.len() > 2 { ALPHABET[n as usize & 0x3f] as char } else { '=' });
    }
    out
}

pub fn clone(url: &str, dest: &Path, token: Option<&str>) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("creating {}: {e}", parent.display()))?;
    }
    let status = git_command(token)
        .arg("clone")
        .arg("--")
        .arg(url)
        .arg(dest)
        .stdin(Stdio::null())
        .status()
        .map_err(|e| format!("failed to run git: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("git clone exited with {status}"))
    }
}

pub fn pull(dest: &Path, token: Option<&str>) -> Result<(), String> {
    let status = git_command(token)
        .args(["-C", &dest.to_string_lossy(), "pull", "--ff-only"])
        .stdin(Stdio::null())
        .status()
        .map_err(|e| format!("failed to run git: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("git pull exited with {status}"))
    }
}

pub fn is_git_repo(dest: &Path) -> bool {
    dest.join(".git").exists()
}

/// Add `remote_name` pointing at `url`, or update it if it already exists.
pub fn ensure_remote(dest: &Path, remote_name: &str, url: &str) -> Result<(), String> {
    let exists = Command::new("git")
        .args(["-C", &dest.to_string_lossy(), "remote", "get-url", remote_name])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dest);
    if exists {
        cmd.args(["remote", "set-url", remote_name, url]);
    } else {
        cmd.args(["remote", "add", remote_name, url]);
    }
    let status = cmd
        .stdin(Stdio::null())
        .status()
        .map_err(|e| format!("failed to run git: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("git remote {remote_name} exited with {status}"))
    }
}

/// Push all local branches (with upstreams) and all tags to `remote_name`.
/// Auth is ephemeral Basic `username:token`, never stored in the repo.
pub fn push_all(
    dest: &Path,
    remote_name: &str,
    username: &str,
    token: Option<&str>,
) -> Result<(), String> {
    for extra in [&["push", "-u", remote_name, "--all"][..], &["push", remote_name, "--tags"][..]] {
        let status = git_command_basic(username, token)
            .arg("-C")
            .arg(dest)
            .args(extra)
            .stdin(Stdio::null())
            .status()
            .map_err(|e| format!("failed to run git: {e}"))?;
        if !status.success() {
            return Err(format!("git push {remote_name} exited with {status}"));
        }
    }
    Ok(())
}

pub fn dest_for(dest_root: &Path, repo_name: &str) -> PathBuf {
    dest_root.join(repo_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_ssh_and_https() {
        assert_eq!(
            normalize_remote("git@github.com:ShareX/ShareX.git"),
            "https://github.com/sharex/sharex.git"
        );
        assert_eq!(
            normalize_remote("https://github.com/ShareX/ShareX"),
            "https://github.com/sharex/sharex.git"
        );
    }

    #[test]
    fn base64_encodes_credentials() {
        assert_eq!(base64_encode("x-access-token:abc"), "eC1hY2Nlc3MtdG9rZW46YWJj");
        assert_eq!(base64_encode("x-access-token:gho_123"), "eC1hY2Nlc3MtdG9rZW46Z2hvXzEyMw==");
        assert_eq!(base64_encode(""), "");
    }
}
