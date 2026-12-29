<#
.SYNOPSIS
    Fork the repo list into github.com/<Target> and clone each fork to <Dest>.

.DESCRIPTION
    Builds forker (release) unless -SkipBuild, then runs it with
    --target <Target> --dest <Dest> --file <ListFile>.

    The list is embedded below and written to repos.txt on first run.
    Edit repos.txt afterwards -- an existing file is used as-is and never
    overwritten. One owner/repo per line, '#' comments allowed.

    Token: use $env:GITHUB_TOKEN (or $env:GH_TOKEN), pass -Token, or enter
    it when prompted. A prompted token is kept in this session only and is
    never written to disk. Classic PAT needs the `repo` scope.

.EXAMPLE
    .\run.ps1
    .\run.ps1 -DryRun
    .\run.ps1 -Update
    .\run.ps1 -SkipFork
#>
param(
    [string]$Target = 'troetz',
    [string]$Dest = 'C:\source',
    [string]$Token = '',
    [string]$ListFile = (Join-Path $PSScriptRoot 'repos.txt'),
    [switch]$DryRun,
    [switch]$SkipFork,
    [switch]$SkipClone,
    [switch]$Update,
    [switch]$FailFast,
    [switch]$SkipBuild
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# The requested list, in order. Written to $ListFile only if it does not exist.
$DefaultRepos = @(
    'shadijhade/glint'
    'westpoint-io/mimik'
    'Dazfasta/hypermouse'
    '0x4m4/hexstrike-ai'
    'doorlessai/explainer-video'
    'actionbook/rust-skills'
    'LewisOrton/tailremote'
    'danieldaeschle/rusty-teams'
    'glincker/awesome-selfhosted-ai'
    'bookorbit/bookorbit'
    'Jaksenc/icon-design'
    'juansebsol/re-pixel'
    'sudiptacmd/homedroid'
    'mixooo/Soranix'
    'dickwu/apple-design-skill'
    'Jeomon/Windows-Use'
    'erkamyaman/safe-anything'
    'ashishpatel26/500-AI-Agents-Projects'
    'Casellus/LiteChat'
    'ShareX/ShareX'
    'anomalyco/hex'
)

# --- List file ---------------------------------------------------------------
if (-not (Test-Path -LiteralPath $ListFile)) {
    $parent = Split-Path -Parent $ListFile
    if ($parent -and -not (Test-Path -LiteralPath $parent)) {
        New-Item -ItemType Directory -Path $parent -Force | Out-Null
    }
    # UTF-8 without BOM, so the first line parses cleanly.
    [System.IO.File]::WriteAllLines(
        $ListFile,
        $DefaultRepos,
        (New-Object System.Text.UTF8Encoding $false)
    )
    Write-Host "Created $ListFile with $($DefaultRepos.Count) repos."
}
else {
    Write-Host "Using $ListFile (edit it to change the list)."
}

# --- Preflight ---------------------------------------------------------------
foreach ($cmd in @('git', 'cargo')) {
    if (-not (Get-Command $cmd -ErrorAction SilentlyContinue)) {
        Write-Error "$cmd was not found on PATH. Install it and retry."
        exit 1
    }
}

# --- Build -------------------------------------------------------------------
if (-not $SkipBuild) {
    cargo build --release --manifest-path (Join-Path $PSScriptRoot 'Cargo.toml')
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

$exe = Join-Path $PSScriptRoot 'target\release\forker.exe'
if (-not (Test-Path -LiteralPath $exe)) {
    Write-Error "forker.exe not found at $exe. Run without -SkipBuild."
    exit 1
}

# --- Token -------------------------------------------------------------------
# Dry-run and clone-only runs need no token.
if ($Token) {
    $env:GITHUB_TOKEN = $Token
}
elseif (-not $env:GITHUB_TOKEN -and -not $env:GH_TOKEN -and -not $DryRun -and -not $SkipFork) {
    $secure = Read-Host "GitHub token (classic PAT with 'repo' scope)" -AsSecureString
    $env:GITHUB_TOKEN = [System.Net.NetworkCredential]::new('', $secure).Password
}
if (-not $env:GITHUB_TOKEN -and -not $env:GH_TOKEN -and -not $DryRun -and -not $SkipFork) {
    Write-Error "No GitHub token: set `$env:GITHUB_TOKEN, pass -Token, or run interactively."
    exit 2
}

# --- Run ---------------------------------------------------------------------
$forkerArgs = @(
    '--target', $Target
    '--dest', $Dest
    '--file', $ListFile
)
if ($DryRun)    { $forkerArgs += '--dry-run' }
if ($SkipFork)  { $forkerArgs += '--skip-fork' }
if ($SkipClone) { $forkerArgs += '--skip-clone' }
if ($Update)    { $forkerArgs += '--update' }
if ($FailFast)  { $forkerArgs += '--fail-fast' }

& $exe @forkerArgs
exit $LASTEXITCODE
