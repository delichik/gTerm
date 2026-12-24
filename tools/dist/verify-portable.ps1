# Verify a Windows portable archive produced by `cargo xtask dist --formats portable`.
#
# Checks the archive itself, not the build machine's intentions:
#   * sidecar `.sha256` (and `SHA256SUMS.txt` when present) match the zip;
#   * exactly the expected product files are inside (4 executables + resources),
#     with NO test fixture / tools / sources / runtime data;
#   * BUILD.txt version/target/toolchain/commit agree with the file name and the
#     repository HEAD;
#   * every shipped executable matches the release binary it was packaged from
#     (when target/<triple>/release is present);
#   * extracted metadata-capable executables answer `--version` with exit 0.
#     `gterm-ui-gpui.exe` is intentionally not smoke-tested this way: it has no
#     metadata CLI and would start the GUI event loop.
#
# Usage (from anywhere):
#   pwsh tools/dist/verify-portable.ps1
#   pwsh tools/dist/verify-portable.ps1 -Zip dist/gterm-<version>-windows-x86_64-portable.zip
#   pwsh tools/dist/verify-portable.ps1 -NoSmoke            # archive/metadata only
#
# Exit code 0 = PASS; non-zero = first failure (message says what/why).
param(
    [string]$Zip = "",
    [string]$DistDir = "",
    [switch]$NoSmoke
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2.0

function Fail([string]$message) {
    Write-Host "VERIFY FAIL: $message" -ForegroundColor Red
    exit 1
}

function Sha256([string]$path) {
    return (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
}

Add-Type -AssemblyName System.IO.Compression.FileSystem
Add-Type -AssemblyName System.IO.Compression

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repo = (Resolve-Path (Join-Path $scriptDir '..\..')).Path
if (-not $DistDir) { $DistDir = Join-Path $repo 'dist' }

if (-not $Zip) {
    if (-not (Test-Path -LiteralPath $DistDir)) { Fail "dist directory not found: $DistDir" }
    $zips = @(Get-ChildItem -LiteralPath $DistDir -Filter '*-portable.zip' -File | Sort-Object LastWriteTime -Descending)
    if ($zips.Count -eq 0) { Fail "no *-portable.zip in $DistDir (run cargo xtask dist --formats portable first)" }
    if ($zips.Count -gt 1) {
        Write-Host "note: $($zips.Count) portable zips in $DistDir; verifying the newest: $($zips[0].Name)" -ForegroundColor Yellow
    }
    $Zip = $zips[0].FullName
}
$Zip = (Resolve-Path -LiteralPath $Zip).Path
if (-not (Test-Path -LiteralPath $Zip -PathType Leaf)) { Fail "zip not found: $Zip" }

$zipName = Split-Path -Leaf $Zip
$zipHash = Sha256 $Zip
$zipInfo = Get-Item -LiteralPath $Zip
Write-Host "== archive: $zipName ($($zipInfo.Length) bytes, sha256 $zipHash)"

# --- 1. Name, sidecar and aggregate checksums -----------------------------------
$nameMatch = [regex]::Match($zipName, '^gterm-(?<version>.+)-(?<platform>[a-z0-9_]+-[a-z0-9_]+)-portable\.zip$')
if (-not $nameMatch.Success) { Fail "zip name does not follow gterm-<version>-<platform>-portable.zip: $zipName" }
$version = $nameMatch.Groups['version'].Value
$platform = $nameMatch.Groups['platform'].Value
if ($platform -ne 'windows-x86_64') {
    Fail "this verifier covers the Windows x86_64 portable zip; got platform '$platform' (Linux/macOS archives are .tar.gz and are not handled here)"
}

$sidecar = "$Zip.sha256"
if (-not (Test-Path -LiteralPath $sidecar -PathType Leaf)) { Fail "missing checksum sidecar: $sidecar" }
$sidecarText = (Get-Content -LiteralPath $sidecar -Raw -Encoding UTF8).Trim()
$sidecarMatch = [regex]::Match($sidecarText, '^(?<hash>[0-9a-fA-F]{64})\s+\*?(?<name>.+)$')
if (-not $sidecarMatch.Success) { Fail "malformed sidecar $sidecar : $sidecarText" }
if ($sidecarMatch.Groups['hash'].Value.ToLowerInvariant() -ne $zipHash) {
    Fail "sidecar hash $($sidecarMatch.Groups['hash'].Value) != actual zip sha256 $zipHash"
}
if ($sidecarMatch.Groups['name'].Value.Trim() -ne $zipName) {
    Fail "sidecar names '$($sidecarMatch.Groups['name'].Value.Trim())', expected '$zipName'"
}
Write-Host "== sidecar .sha256 matches"

$sums = Join-Path $DistDir 'SHA256SUMS.txt'
if (Test-Path -LiteralPath $sums -PathType Leaf) {
    $line = @(Get-Content -LiteralPath $sums -Encoding UTF8 | Where-Object { $_ -match [regex]::Escape($zipName) })
    if ($line.Count -eq 0) { Fail "SHA256SUMS.txt does not list $zipName; re-run cargo xtask checksums --dir dist" }
    $sumsMatch = [regex]::Match($line[0].Trim(), '^(?<hash>[0-9a-fA-F]{64})\s+\*?(?<name>.+)$')
    if (-not $sumsMatch.Success -or $sumsMatch.Groups['hash'].Value.ToLowerInvariant() -ne $zipHash) {
        Fail "SHA256SUMS.txt hash for $zipName does not match the zip: $($line[0])"
    }
    Write-Host "== SHA256SUMS.txt matches"
} else {
    Write-Host "note: dist/SHA256SUMS.txt is absent; sidecar verified (run cargo xtask checksums --dir dist to generate the aggregate)" -ForegroundColor Yellow
}

# --- 2. Expected content from the repository -------------------------------------
$expectedExes = @(
    'gterm.exe',
    'gterm-ui-gpui.exe',
    'gterm-session-worker.exe',
    'gterm-mcp-daemon.exe'
)
$expectedFonts = @(
    'DejaVuSansMono.ttf',
    'DejaVuSansMono-Bold.ttf',
    'DejaVuSansMono-Oblique.ttf',
    'DejaVuSansMono-BoldOblique.ttf',
    'NotoSansMonoCJKsc-GB2312-Subset.otf',
    'LICENSE-DejaVu.txt',
    'LICENSE-NotoSansMonoCJK-OFL-1.1.txt'
)
$themesDir = Join-Path $repo 'assets\themes'
$expectedThemes = @(Get-ChildItem -LiteralPath $themesDir -Filter '*.toml' -File | ForEach-Object { $_.Name } | Sort-Object)
if ($expectedThemes.Count -eq 0) { Fail "no source themes under $themesDir" }
$expectedTop = @('BUILD.txt', 'LICENSE', 'PORTABLE.txt', 'README.md', 'gterm-portable.cmd')
$expected = New-Object 'System.Collections.Generic.HashSet[string]'
foreach ($name in $expectedExes + $expectedTop) { [void]$expected.Add($name) }
foreach ($name in $expectedFonts) { [void]$expected.Add("fonts/$name") }
foreach ($name in $expectedThemes) { [void]$expected.Add("themes/$name") }

# Any of these inside the archive means test/tooling/source or runtime data leaked
# into the portable product. `themes/*.toml` is the only allowed TOML content.
$forbiddenPattern = '(^|/)(tools|tests?|vendor|src|target|keys|logs?|\.git|\.work|data)(/|$)|ssh-sftp-fixture|\.go$|go\.(mod|sum)$|Cargo\.(toml|lock)$|\.(pdb|log|rs)$'

# --- 3. Inspect the archive ---------------------------------------------------------
$archive = [IO.Compression.ZipFile]::OpenRead($Zip)
$entries = @{}
$contents = @{}
try {
    foreach ($entry in $archive.Entries) {
        $name = $entry.FullName
        if ($entries.ContainsKey($name)) { Fail "duplicate zip entry: $name" }
        $entries[$name] = $entry.Length
    }
    $names = @($entries.Keys | Sort-Object)
    foreach ($name in $names) {
        if ($forbiddenPattern -and ($name -match $forbiddenPattern)) {
            Fail "archive contains a file that must never ship: $name"
        }
        if (-not $expected.Contains($name)) {
            Fail "unexpected archive entry (not part of the portable product contents): $name"
        }
    }
    foreach ($name in @($expected | Sort-Object)) {
        if (-not $entries.ContainsKey($name)) { Fail "archive is missing required entry: $name" }
    }
    Write-Host "== contents: $($names.Count) entries, exactly the expected product files (no fixtures/tools/sources/temp data)"

    # Executables must be real payloads, not placeholders.
    foreach ($exe in $expectedExes) {
        if ($entries[$exe] -lt 500000) { Fail "$exe is suspiciously small ($($entries[$exe]) bytes) for a release executable" }
    }

    function Read-EntryText([string]$name) {
        $entry = $archive.GetEntry($name)
        if (-not $entry) { Fail "archive is missing $name" }
        $reader = New-Object IO.StreamReader($entry.Open(), [Text.Encoding]::UTF8)
        try { return $reader.ReadToEnd() } finally { $reader.Close() }
    }

    $buildTxt = Read-EntryText 'BUILD.txt'
    $portableTxt = Read-EntryText 'PORTABLE.txt'
    $readme = Read-EntryText 'README.md'
} finally {
    $archive.Dispose()
}

# --- 4. Metadata -----------------------------------------------------------------------
if ($buildTxt -notmatch '(?m)^version\s*:\s*(\S+)\s*$') { Fail "BUILD.txt has no version line: $buildTxt" }
$buildVersion = $Matches[1]
if ($buildVersion -ne $version) { Fail "BUILD.txt version '$buildVersion' does not match archive name version '$version'" }
if ($buildTxt -notmatch '(?m)^target\s*:\s*(\S+)\s*$') { Fail "BUILD.txt has no target line" }
$buildTarget = $Matches[1]
if ($buildTarget -notmatch '^x86_64-pc-windows-(gnu|msvc)$') { Fail "BUILD.txt target '$buildTarget' is not a Windows x86_64 target" }
if ($buildTxt -notmatch '(?m)^rustc\s*:\s*(rustc .+)$') { Fail "BUILD.txt has no rustc line" }
$buildRustc = $Matches[1]
if ($buildTxt -notmatch '(?m)^commit\s*:\s*(\S+)\s*$') { Fail "BUILD.txt has no commit line" }
$buildCommit = $Matches[1]
$head = (& git -C $repo rev-parse --short HEAD 2>$null | Out-String).Trim()
if ($head) {
    if (-not $buildCommit.StartsWith($head)) {
        Fail "BUILD.txt commit '$buildCommit' does not match HEAD '$head' (stale archive?)"
    }
    if ($buildCommit.EndsWith('-dirty')) {
        Write-Host "note: BUILD.txt commit is '$buildCommit' - the release was built from a tree with uncommitted changes" -ForegroundColor Yellow
    }
}
Write-Host "== BUILD.txt: version $buildVersion, target $buildTarget, $buildRustc, commit $buildCommit"

if ($portableTxt -notmatch 'gterm-ui-gpui\*') { Fail "PORTABLE.txt does not document the GPUI primary Shell (gterm-ui-gpui*)" }
if ($portableTxt -match 'gterm-ui\*') { Fail "PORTABLE.txt still documents the removed Slint fallback Shell (gterm-ui*)" }
if ($readme -notmatch 'gterm') { Fail "README.md in the archive looks wrong (no 'gterm' text)" }
Write-Host "== PORTABLE.txt / README.md present and document the GPUI Shell only"

# --- 5. Extract, compare with release binaries, smoke --------------------------------
$extractRoot = Join-Path $repo 'target\dist-verify'
$extractDir = Join-Path $extractRoot ($zipName -replace '\.zip$', '')
if (Test-Path -LiteralPath $extractDir) { Remove-Item -LiteralPath $extractDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $extractDir | Out-Null
[IO.Compression.ZipFile]::ExtractToDirectory($Zip, $extractDir)
Write-Host "== extracted to $extractDir"

$releaseDir = Join-Path $repo (Join-Path 'target' (Join-Path $buildTarget 'release'))
if (Test-Path -LiteralPath $releaseDir) {
    foreach ($exe in $expectedExes) {
        $packaged = Join-Path $extractDir $exe
        $release = Join-Path $releaseDir $exe
        if (-not (Test-Path -LiteralPath $release -PathType Leaf)) {
            Fail "release binary missing for packaged ${exe}: $release"
        }
        $packagedHash = Sha256 $packaged
        $releaseHash = Sha256 $release
        if ($packagedHash -ne $releaseHash) {
            Fail "$exe in the zip does not match $release (packaged $packagedHash vs release $releaseHash) - stale archive?"
        }
    }
    Write-Host "== all 4 packaged executables match target/$buildTarget/release byte-for-byte"
} else {
    Write-Host "note: $releaseDir is absent; could not compare packaged executables with release binaries" -ForegroundColor Yellow
}

if (-not $NoSmoke) {
    $smokeExes = @('gterm.exe', 'gterm-session-worker.exe', 'gterm-mcp-daemon.exe')
    foreach ($exe in $smokeExes) {
        $path = Join-Path $extractDir $exe
        $output = @(& $path --version 2>&1 | ForEach-Object { "$_" })
        if ($LASTEXITCODE -ne 0) { Fail "$exe --version exited with $LASTEXITCODE (output: $($output -join ' | '))" }
        $text = ($output -join ' ').Trim()
        if (-not $text) { Fail "$exe --version produced no output" }
        Write-Host "== smoke $exe --version -> $text"
    }
    Write-Host "== skipped gterm-ui-gpui.exe --version on purpose (argv-less GPUI Shell; starts the GUI event loop)"
}

Write-Host ""
Write-Host "VERIFY PASS: $zipName" -ForegroundColor Green
Write-Host "  sha256    : $zipHash"
Write-Host "  version   : $buildVersion"
Write-Host "  target    : $buildTarget ($buildRustc)"
Write-Host "  commit    : $buildCommit"
Write-Host "  extracted : $extractDir"
