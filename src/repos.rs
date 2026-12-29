use std::collections::HashSet;

/// The 21 repos requested, in the order given.
pub const DEFAULT_REPOS: &[&str] = &[
    "shadijhade/glint",
    "westpoint-io/mimik",
    "Dazfasta/hypermouse",
    "0x4m4/hexstrike-ai",
    "doorlessai/explainer-video",
    "actionbook/rust-skills",
    "LewisOrton/tailremote",
    "danieldaeschle/rusty-teams",
    "glincker/awesome-selfhosted-ai",
    "bookorbit/bookorbit",
    "Jaksenc/icon-design",
    "juansebsol/re-pixel",
    "sudiptacmd/homedroid",
    "mixooo/Soranix",
    "dickwu/apple-design-skill",
    "Jeomon/Windows-Use",
    "erkamyaman/safe-anything",
    "ashishpatel26/500-AI-Agents-Projects",
    "Casellus/LiteChat",
    "ShareX/ShareX",
    "anomalyco/hex",
];

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RepoRef {
    pub owner: String,
    pub name: String,
}

impl RepoRef {
    pub fn new(owner: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            owner: owner.into(),
            name: name.into(),
        }
    }

    pub fn full_name(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }

    /// `https://github.com/<target>/<name>.git`
    pub fn clone_url(&self, target_owner: &str) -> String {
        format!(
            "https://github.com/{}/{}.git",
            target_owner, self.name
        )
    }

    /// Parse `owner/repo`, an `https://github.com/owner/repo` URL, or
    /// `git@github.com:owner/repo.git`.
    pub fn parse(input: &str) -> Result<Self, String> {
        let mut s = input.trim().trim_end_matches('/').trim();
        if s.is_empty() {
            return Err("empty repo reference".into());
        }
        if let Some(rest) = s.strip_prefix("git@github.com:") {
            s = rest;
        } else if let Some(rest) = s
            .strip_prefix("https://github.com/")
            .or_else(|| s.strip_prefix("http://github.com/"))
            .or_else(|| s.strip_prefix("ssh://git@github.com/"))
        {
            s = rest;
        }
        let s = s.strip_suffix(".git").unwrap_or(s);
        let mut parts = s.splitn(2, '/');
        let (Some(owner), Some(name)) = (parts.next(), parts.next()) else {
            return Err(format!(
                "invalid repo reference {input:?}: expected owner/repo"
            ));
        };
        if parts.next().is_some()
            || owner.is_empty()
            || name.is_empty()
            || owner.contains(char::is_whitespace)
            || name.contains(char::is_whitespace)
            || name.contains('/')
        {
            return Err(format!(
                "invalid repo reference {input:?}: expected owner/repo"
            ));
        }
        Ok(Self::new(owner.to_string(), name.to_string()))
    }
}

/// Parse a `--file` list: one repo per line, `#` comments, blank lines ignored.
pub fn parse_repos_text(text: &str) -> Result<Vec<RepoRef>, String> {
    let mut out = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        out.push(
            RepoRef::parse(line).map_err(|e| format!("line {}: {e}", idx + 1))?,
        );
    }
    Ok(out)
}

/// Deduplicate case-insensitively by `owner/repo`, preserving first occurrence.
pub fn dedup(repos: Vec<RepoRef>) -> Vec<RepoRef> {
    let mut seen = HashSet::new();
    repos
        .into_iter()
        .filter(|r| seen.insert(r.full_name().to_ascii_lowercase()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_and_urls() {
        assert_eq!(
            RepoRef::parse("ShareX/ShareX").unwrap(),
            RepoRef::new("ShareX", "ShareX")
        );
        assert_eq!(
            RepoRef::parse("https://github.com/ShareX/ShareX/").unwrap(),
            RepoRef::new("ShareX", "ShareX")
        );
        assert_eq!(
            RepoRef::parse("git@github.com:ShareX/ShareX.git").unwrap(),
            RepoRef::new("ShareX", "ShareX")
        );
    }

    #[test]
    fn rejects_malformed() {
        for bad in ["", "justname", "a/b/c", "/repo", "owner/", "a b/c"] {
            assert!(RepoRef::parse(bad).is_err(), "{bad:?} should fail");
        }
    }

    #[test]
    fn file_parsing_skips_comments_and_blanks() {
        let repos = parse_repos_text("# comment\n\na/b\nhttps://github.com/c/d.git\n").unwrap();
        assert_eq!(
            repos,
            vec![RepoRef::new("a", "b"), RepoRef::new("c", "d")]
        );
    }

    #[test]
    fn defaults_are_unique_and_parseable() {
        let parsed: Vec<_> = DEFAULT_REPOS
            .iter()
            .map(|r| RepoRef::parse(r).unwrap())
            .collect();
        assert_eq!(parsed.len(), 21);
        assert_eq!(dedup(parsed).len(), 21);
    }
}
