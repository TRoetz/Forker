<#
.SYNOPSIS
    Create each cloned repo on Gitea and push the local clone to it.

.DESCRIPTION
    Builds forker (release) unless -SkipBuild, then runs it with
    --gitea-url <GiteaUrl> --gitea-owner <Owner> --dest <Dest> --file <ListFile>.
    For each repo in the list it creates <Owner>/<repo> on Gitea (skipping
    repos that already exist), adds a `gitea` remote to the local clone
    under <Dest>, and pushes all branches + tags.

    The local clones must exist first (run .\run.ps1).

    Token: -GiteaToken, $env:GITEA_TOKEN, the git credential store for the
    Gitea host, or a secure prompt. Kept in this session only.

.EXAMPLE
    .\run-gitea.ps1
    .\run-gitea.ps1 -DryRun
    .\run-gitea.ps1 -Private
#>
param(
    [string]$GiteaUrl = 'http://192.168.10.31:3001',
    [string]$Owner = 'roetzt',
    [string]$Dest = 'C:\source',
    [string]$GiteaToken = '',
    [string]$ListFile = (Join-Path $PSScriptRoot 'repos.txt'),
    [switch]$DryRun,
    [switch]$Private,
    [switch]$FailFast,
    [switch]$SkipBuild
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if (-not (Test-Path -LiteralPath $ListFile)) {
    Write-Error "List file not found: $ListFile (run .\run.ps1 first, or pass -ListFile)."
    exit 1
}

foreach ($cmd in @('git', 'cargo')) {
    if (-not (Get-Command $cmd -ErrorAction SilentlyContinue)) {
        Write-Error "$cmd was not found on PATH. Install it and retry."
        exit 1
    }
}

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
if ($GiteaToken) {
    $env:GITEA_TOKEN = $GiteaToken
}
elseif (-not $env:GITEA_TOKEN -and -not $DryRun) {
    # Try the git credential store for this host (e.g. ~/.git-credentials).
    try {
        $uri = [System.Uri]::new($GiteaUrl)
        $query = "protocol=$($uri.Scheme)`nhost=$($uri.Authority)`n`n"
        $cred = $query | git credential fill 2>$null | Where-Object { $_ -like 'password=*' } | Select-Object -First 1
        if ($cred) { $env:GITEA_TOKEN = $cred.Substring('password='.Length) }
    }
    catch { }
}
if (-not $env:GITEA_TOKEN -and -not $DryRun) {
    $secure = Read-Host "Gitea API token for $Owner (needs write:repository)" -AsSecureString
    $env:GITEA_TOKEN = [System.Net.NetworkCredential]::new('', $secure).Password
}
if (-not $env:GITEA_TOKEN -and -not $DryRun) {
    Write-Error "No Gitea token: set `$env:GITEA_TOKEN, pass -GiteaToken, or run interactively."
    exit 2
}

# --- Run ---------------------------------------------------------------------
$forkerArgs = @(
    '--gitea-url', $GiteaUrl
    '--gitea-owner', $Owner
    '--dest', $Dest
    '--file', $ListFile
)
if ($DryRun)  { $forkerArgs += '--dry-run' }
if ($Private) { $forkerArgs += '--gitea-private' }
if ($FailFast) { $forkerArgs += '--fail-fast' }

& $exe @forkerArgs
exit $LASTEXITCODE
