mod gitea;
mod github;
mod git;
mod repos;

use clap::Parser;
use std::path::PathBuf;
use std::time::Duration;

use github::Github;
use repos::{dedup, parse_repos_text, RepoRef, DEFAULT_REPOS};

#[derive(Parser, Debug)]
#[command(name = "forker", version, about = "Fork GitHub repos into your account and clone them locally.")]
struct Args {
    /// Target GitHub account the forks are created under.
    #[arg(long, env = "FORKER_TARGET", default_value = "troetz")]
    target: String,

    /// Local directory each repo is cloned into (`<dest>/<repo>`).
    #[arg(long, env = "FORKER_DEST", default_value = r"C:\source")]
    dest: PathBuf,

    /// GitHub token (classic PAT with `repo` scope, or fine-grained token
    /// with fork + contents access). Defaults to $GITHUB_TOKEN / $GH_TOKEN.
    #[arg(long, env = "GITHUB_TOKEN")]
    token: Option<String>,

    /// Comma-separated `owner/repo` list. Overrides the built-in default list
    /// when combined with --file; both may be given.
    #[arg(long, value_delimiter = ',')]
    repos: Vec<String>,

    /// File with one `owner/repo` per line (`#` comments allowed).
    #[arg(long)]
    file: Option<PathBuf>,

    /// Print what would be forked/cloned; make no API calls and no clones.
    #[arg(long)]
    dry_run: bool,

    /// Only clone; skip forking.
    #[arg(long)]
    skip_fork: bool,

    /// Only fork; skip cloning.
    #[arg(long)]
    skip_clone: bool,

    /// `git pull --ff-only` clones that already exist instead of skipping.
    #[arg(long)]
    update: bool,

    /// Stop at the first failed repo instead of continuing.
    #[arg(long)]
    fail_fast: bool,

    /// How long to wait for an asynchronously-created fork to appear.
    #[arg(long, default_value_t = 300)]
    fork_timeout_secs: u64,

    /// Poll interval while waiting for a fork.
    #[arg(long, default_value_t = 5)]
    poll_interval_secs: u64,

    /// GitHub API base URL (override for GitHub Enterprise).
    #[arg(long, default_value = "https://api.github.com")]
    api_base: String,

    /// Gitea mode: create each repo under --gitea-owner and push the local
    /// clone to it. When set, GitHub forking/cloning is skipped.
    #[arg(long, env = "FORKER_GITEA_URL")]
    gitea_url: Option<String>,

    /// Account on the Gitea instance the repos are created under.
    #[arg(long, env = "FORKER_GITEA_OWNER", default_value = "roetzt")]
    gitea_owner: String,

    /// Gitea API token (needs write:repository). Defaults to $GITEA_TOKEN.
    #[arg(long, env = "GITEA_TOKEN")]
    gitea_token: Option<String>,

    /// Create private repos on Gitea (default: public).
    #[arg(long)]
    gitea_private: bool,
}

#[derive(Debug)]
enum Outcome {
    Forked,
    AlreadyForked,
    ForkSkipped,
    Cloned,
    AlreadyCloned,
    Updated,
    CloneSkipped,
    RepoCreated,
    RepoExists,
    DryRun,
    Pushed,
    Failed(String),
}

impl Outcome {
    fn label(&self) -> &'static str {
        match self {
            Outcome::Forked => "forked",
            Outcome::AlreadyForked => "fork exists",
            Outcome::ForkSkipped => "fork skipped",
            Outcome::Cloned => "cloned",
            Outcome::AlreadyCloned => "already cloned",
            Outcome::Updated => "updated",
            Outcome::CloneSkipped => "clone skipped",
            Outcome::RepoCreated => "gitea created",
            Outcome::RepoExists => "gitea exists",
            Outcome::DryRun => "dry-run",
            Outcome::Pushed => "pushed",
            Outcome::Failed(_) => "FAILED",
        }
    }
}

fn main() {
    let args = Args::parse();
    if let Err(e) = run(&args) {
        eprintln!("forker: {e}");
        std::process::exit(2);
    }
}

fn run(args: &Args) -> Result<(), String> {
    if args.gitea_url.is_some() {
        run_gitea(args)
    } else {
        run_github(args)
    }
}

fn run_github(args: &Args) -> Result<(), String> {
    let repos = resolve_repos(args)?;
    println!(
        "target: {}  dest: {}  repos: {}",
        args.target,
        args.dest.display(),
        repos.len()
    );
    if args.dry_run {
        println!("[dry-run] no API calls, no clones");
    }

    let token = args
        .token
        .clone()
        .or_else(|| std::env::var("GH_TOKEN").ok().filter(|t| !t.is_empty()));
    if !args.dry_run && !args.skip_fork && token.as_deref().unwrap_or("").is_empty() {
        return Err(
            "no GitHub token: set GITHUB_TOKEN (classic PAT with `repo` scope) or pass --token".into(),
        );
    }

    let client = token.as_deref().map(|t| {
        Github::new(
            t.to_string(),
            args.api_base.clone(),
            Duration::from_secs(args.fork_timeout_secs.max(1)),
            Duration::from_secs(args.poll_interval_secs.max(1)),
        )
    });

    let mut failures = 0usize;
    let mut results: Vec<(RepoRef, Vec<Outcome>)> = Vec::new();

    for repo in &repos {
        let mut outcomes = Vec::new();

        // --- fork ---
        if args.skip_fork || args.dry_run {
            outcomes.push(Outcome::ForkSkipped);
        } else {
            let client = client.as_ref().expect("token checked above");
            println!("[fork] {} -> {}/{}", repo.full_name(), args.target, repo.name);
            match client.fork(&repo.owner, &repo.name, &args.target) {
                Ok(github::ForkOutcome::Created(info)) => {
                    outcomes.push(Outcome::Forked);
                    println!("       {} ({})", info.full_name, info.html_url.as_deref().unwrap_or(""));
                }
                Ok(github::ForkOutcome::AlreadyExists) => outcomes.push(Outcome::AlreadyForked),
                Ok(github::ForkOutcome::Pending) => {
                    outcomes.push(Outcome::Failed(format!(
                        "fork: still not visible after {}s; re-run (idempotent)",
                        args.fork_timeout_secs
                    )));
                }
                Err(e) => outcomes.push(Outcome::Failed(format!("fork: {e}"))),
            }
            if matches!(outcomes.last(), Some(Outcome::Failed(_))) {
                failures += 1;
                results.push((repo.clone(), outcomes));
                if args.fail_fast { break; }
                continue; // Do not clone a repo whose fork failed.
            }
        }

        // --- clone ---
        if args.skip_clone || args.dry_run {
            outcomes.push(Outcome::CloneSkipped);
        } else {
            let dest = git::dest_for(&args.dest, &repo.name);
            let url = repo.clone_url(&args.target);
            match git::inspect(&dest, &url) {
                Ok(git::CloneState::Existing) if !args.update => {
                    outcomes.push(Outcome::AlreadyCloned);
                }
                Ok(git::CloneState::Existing) => {
                    println!("[clone] updating {}", dest.display());
                    match git::pull(&dest, token.as_deref()) {
                        Ok(()) => outcomes.push(Outcome::Updated),
                        Err(e) => outcomes.push(Outcome::Failed(format!("pull: {e}"))),
                    }
                }
                Ok(git::CloneState::Missing) => {
                    println!("[clone] {url} -> {}", dest.display());
                    match git::clone(&url, &dest, token.as_deref()) {
                        Ok(()) => outcomes.push(Outcome::Cloned),
                        Err(e) => outcomes.push(Outcome::Failed(format!("clone: {e}"))),
                    }
                }
                Ok(git::CloneState::WrongRemote(remote)) => {
                    outcomes.push(Outcome::Failed(format!(
                        "{} exists but origin is {remote}, expected {url} (not overwriting)",
                        dest.display()
                    )));
                }
                Err(e) => outcomes.push(Outcome::Failed(format!("inspect {}: {e}", dest.display()))),
            }
            if matches!(outcomes.last(), Some(Outcome::Failed(_))) {
                failures += 1;
                if args.fail_fast { break; }
            }
        }
        results.push((repo.clone(), outcomes));
    }

    println!("\nsummary:");
    for (repo, outcomes) in &results {
        let labels: Vec<_> = outcomes.iter().map(Outcome::label).collect();
        let detail = outcomes
            .iter()
            .find_map(|o| match o {
                Outcome::Failed(m) => Some(m.as_str()),
                _ => None,
            })
            .map(|m| format!(" — {m}"))
            .unwrap_or_default();
        println!("  {:<45} {}{}", repo.full_name(), labels.join(", "), detail);
    }
    if failures > 0 {
        eprintln!("forker: {failures} repo(s) failed");
        std::process::exit(1);
    }
    Ok(())
}

/// Gitea mode: create each repo under `--gitea-owner` and push the local
/// clone (`<dest>/<repo>`) to it. Idempotent: existing repos are reused
/// and the `gitea` remote is added/updated in place.
fn run_gitea(args: &Args) -> Result<(), String> {
    let base = args.gitea_url.as_deref().unwrap().trim_end_matches('/').to_string();
    let repos = resolve_repos(args)?;
    println!(
        "gitea: {base}  owner: {}  dest: {}  repos: {}",
        args.gitea_owner,
        args.dest.display(),
        repos.len()
    );
    if args.dry_run {
        println!("[dry-run] no API calls, no pushes");
    }

    let token = args.gitea_token.clone();
    if !args.dry_run && token.as_deref().unwrap_or("").is_empty() {
        return Err(
            "no Gitea token: set GITEA_TOKEN (needs write:repository) or pass --gitea-token".into(),
        );
    }
    let client = token.as_deref().map(|t| gitea::Gitea::new(t.to_string(), base.clone()));

    let mut failures = 0usize;
    let mut results: Vec<(RepoRef, Vec<Outcome>)> = Vec::new();
    for repo in &repos {
        let mut outcomes = Vec::new();
        let dest = git::dest_for(&args.dest, &repo.name);
        let gitea_url = format!("{base}/{}/{}.git", args.gitea_owner, repo.name);

        if args.dry_run {
            println!("[gitea] would create {}/{} and push {} -> {gitea_url}", args.gitea_owner, repo.name, dest.display());
            outcomes.push(Outcome::DryRun);
            results.push((repo.clone(), outcomes));
            continue;
        }
        if !git::is_git_repo(&dest) {
            outcomes.push(Outcome::Failed(format!("no local clone at {} (run the GitHub fork/clone first)", dest.display())));
            failures += 1;
            results.push((repo.clone(), outcomes));
            if args.fail_fast { break; }
            continue;
        }

        let client = client.as_ref().expect("token checked above");
        match client.ensure_repo(&args.gitea_owner, &repo.name, args.gitea_private) {
            Ok(gitea::CreateOutcome::Created(info)) => {
                outcomes.push(Outcome::RepoCreated);
                println!("       {} ({})", info.full_name, info.html_url.as_deref().unwrap_or(""));
            }
            Ok(gitea::CreateOutcome::AlreadyExists) => outcomes.push(Outcome::RepoExists),
            Err(e) => {
                outcomes.push(Outcome::Failed(format!("create: {e}")));
                failures += 1;
                results.push((repo.clone(), outcomes));
                if args.fail_fast { break; }
                continue; // Do not push to a repo that was not created.
            }
        }

        match git::ensure_remote(&dest, "gitea", &gitea_url)
            .and_then(|()| git::push_all(&dest, "gitea", &args.gitea_owner, token.as_deref()))
        {
            Ok(()) => outcomes.push(Outcome::Pushed),
            Err(e) => {
                outcomes.push(Outcome::Failed(format!("push: {e}")));
                failures += 1;
            }
        }
        results.push((repo.clone(), outcomes));
    }

    println!("\nsummary:");
    for (repo, outcomes) in &results {
        let labels: Vec<_> = outcomes.iter().map(Outcome::label).collect();
        let detail = outcomes
            .iter()
            .find_map(|o| match o {
                Outcome::Failed(m) => Some(m.as_str()),
                _ => None,
            })
            .map(|m| format!(" — {m}"))
            .unwrap_or_default();
        println!("  {:<45} {}{}", repo.full_name(), labels.join(", "), detail);
    }
    if failures > 0 {
        eprintln!("forker: {failures} repo(s) failed");
        std::process::exit(1);
    }
    Ok(())
}

fn resolve_repos(args: &Args) -> Result<Vec<RepoRef>, String> {
    let mut parsed: Vec<RepoRef> = Vec::new();
    if !args.repos.is_empty() {
        for r in &args.repos {
            parsed.push(RepoRef::parse(r)?);
        }
    }
    if let Some(file) = &args.file {
        let text = std::fs::read_to_string(file)
            .map_err(|e| format!("reading {}: {e}", file.display()))?;
        parsed.extend(parse_repos_text(&text)?);
    }
    if parsed.is_empty() {
        parsed = DEFAULT_REPOS.iter().map(|r| RepoRef::parse(r).unwrap()).collect();
    }
    Ok(dedup(parsed))
}
