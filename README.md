# forker

Fork a list of GitHub repos into your account, then clone each fork locally.

By default it forks the 21 repos from the original request into
`github.com/troetz` and clones them under `C:\source\<repo>`.

## Build

```powershell
cargo build --release
# binary: target\release\forker.exe
```


## Quick start

```powershell
.\run.ps1             # builds, prompts for a token if needed, forks + clones to C:\source
.\run.ps1 -DryRun     # preview only
.\run.ps1 -Update     # pull --ff-only existing clones
```

`run.ps1` uses `repos.txt` (created from the built-in list on first run;
edit it to change the list) and forwards its flags to `forker`.

## Gitea

After cloning, mirror the local clones to a Gitea instance (create the
repo if missing, then push all branches + tags via a `gitea` remote):

```powershell
.\run-gitea.ps1            # http://192.168.10.31:3001, owner roetzt
.\run-gitea.ps1 -DryRun
```

Token: `$env:GITEA_TOKEN`, `-GiteaToken`, the git credential store for the
Gitea host, or a prompt. Re-running is idempotent (existing repos are
reused, `gitea` remote updated in place). Equivalent flags:
`forker --gitea-url <url> --gitea-owner roetzt`.

## Usage

```powershell
# Token: classic PAT with the `repo` scope (fine-grained tokens need
# fork + contents permissions). Keep it out of argv where possible.
$env:GITHUB_TOKEN = "..."

.\target\release\forker.exe            # fork + clone the default list
.\target\release\forker.exe --dry-run  # preview, no API calls / clones
.\target\release\forker.exe --skip-fork  # clone only (forks already exist)
.\target\release\forker.exe --update   # pull --ff-only existing clones
.\target\release\forker.exe --target troetz --dest C:\source
```

### Custom repo lists

```powershell
.\target\release\forker.exe --repos "owner/repo,other/repo"
.\target\release\forker.exe --file repos.txt
```

`repos.txt` — one `owner/repo` per line, `#` comments allowed. Full
`https://github.com/owner/repo` and `git@github.com:owner/repo.git` forms
are accepted too. `--repos` and `--file` combine; duplicates are dropped.

Environment variables: `GITHUB_TOKEN` (or `GH_TOKEN`), `FORKER_TARGET`,
`FORKER_DEST`. CLI flags override them.

## Behaviour

- Idempotent: existing forks are detected before POSTing; existing clones
  with the right `origin` are skipped (`--update` pulls them instead).
- A repo whose fork fails is not cloned; other repos still run unless
  `--fail-fast`. Exit code is `1` if any repo failed, `2` for usage errors.
- Forks are created asynchronously by GitHub, so `forker` polls until the
  fork appears (default 300 s).
- Clones use the `git` CLI with full history. When a token is present it is
  sent as an ephemeral `http.extraHeader` — never written to `.git/config`
  or the remote URL.
