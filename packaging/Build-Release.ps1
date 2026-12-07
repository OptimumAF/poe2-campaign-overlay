[CmdletBinding()]
param([Parameter(Mandatory)][string]$Compiler)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath $root
try {
    if (git status --porcelain --untracked-files=normal) {
        throw 'Build releases from a clean, audited Git commit.'
    }
    $commit = git rev-parse HEAD
    if ($LASTEXITCODE -or $commit -notmatch '^[0-9a-f]{40}$') { throw 'Git commit unavailable.' }
    $compilerVersion = '6.7.3'
    if ((Get-AuthenticodeSignature -LiteralPath $Compiler).Status -ne 'Valid') {
        throw 'The Inno Setup compiler signature did not validate.'
    }

    $build = Join-Path $root '.build'
    $temp = if ($env:GITHUB_ACTIONS -eq 'true' -or -not $env:TEMP) { Join-Path $build 'temp' } else { $env:TEMP }
    New-Item -ItemType Directory -Path $temp -Force | Out-Null
    $env:TEMP = $temp
    $env:TMP = $temp
    $env:CARGO_HOME = Join-Path $build 'cargo'
    $env:CARGO_TARGET_DIR = Join-Path $build 'target'
    $target = 'x86_64-pc-windows-msvc'
    $sysroot = (rustc --print sysroot).Trim()
    if ($LASTEXITCODE -or -not $sysroot) { throw 'Could not locate the pinned Rust toolchain.' }
    $env:CARGO_ENCODED_RUSTFLAGS = @(
        '-C', 'target-feature=+crt-static',
        '--remap-path-prefix', "$root=/campaign-overlay",
        '--remap-path-prefix', "$env:CARGO_HOME=/cargo",
        '--remap-path-prefix', "$sysroot=/rust-toolchain"
    ) -join [char]31
    cargo fmt --all -- --check
    if ($LASTEXITCODE) { throw 'Formatting check failed.' }
    cargo clippy --locked --all-targets --target $target -- -D warnings
    if ($LASTEXITCODE) { throw 'Clippy failed.' }
    cargo test --locked --target $target
    if ($LASTEXITCODE) { throw 'Tests failed.' }
    cargo build --locked --release --target $target
    if ($LASTEXITCODE) { throw 'Release build failed.' }

    $metadataJson = cargo metadata --locked --format-version 1 --filter-platform $target
    if ($LASTEXITCODE) { throw 'Could not resolve exact license inventory.' }
    $metadata = $metadataJson | ConvertFrom-Json
    $package = $metadata.packages | Where-Object { -not $_.source }
    $version = $package.version
    if ($version -notmatch '^\d+\.\d+\.\d+(?:-beta\.[1-9]\d*)?$') { throw "Unexpected release version $version." }
    $session = Join-Path $build ("release-$version-" + [Guid]::NewGuid().ToString('N'))
    $stage = (New-Item -ItemType Directory -Path (Join-Path $session 'payload')).FullName
    $out = (New-Item -ItemType Directory -Path (Join-Path $session 'assets')).FullName
    Copy-Item -LiteralPath (Join-Path $env:CARGO_TARGET_DIR "$target\release\campaign-overlay.exe") -Destination (Join-Path $stage 'Campaign Overlay.exe')
    Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination (Join-Path $stage 'LICENSE.txt')
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'Getting Started.txt') -Destination $stage
    @("Version $version", "Commit $commit", "Target $target", "Toolchain $(rustc --version)", "Installer Inno Setup $compilerVersion", 'Signature unsigned') |
        Set-Content -LiteralPath (Join-Path $stage 'BUILD-INFO.txt') -Encoding utf8

    $notices = Join-Path $stage 'THIRD-PARTY-NOTICES.txt'
    Get-Content -LiteralPath (Join-Path $root 'THIRD-PARTY-NOTICES.md') |
        Set-Content -LiteralPath $notices -Encoding utf8
    foreach ($license in Get-ChildItem -LiteralPath (Join-Path $root 'licenses') -File | Sort-Object Name) {
        Add-Content -LiteralPath $notices -Value @('', "==== $($license.Name) ====", (Get-Content -LiteralPath $license.FullName -Raw))
    }
    foreach ($dependency in $metadata.packages | Where-Object source | Sort-Object name, version) {
        if ($dependency.source -ne 'registry+https://github.com/rust-lang/crates.io-index' -or -not $dependency.license) {
            throw "Unreviewed dependency source or license for $($dependency.name)."
        }
        $licenses = @(Get-ChildItem -LiteralPath (Split-Path -Parent $dependency.manifest_path) -File |
            Where-Object Name -Match '^(LICENSE|LICENCE|COPYING|NOTICE)' | Sort-Object Name)
        if ($licenses.Count -eq 0) { throw "No license text for $($dependency.name) $($dependency.version)." }
        $source = "https://crates.io/crates/$($dependency.name)/$($dependency.version)"
        Add-Content -LiteralPath $notices -Value @('', "==== $($dependency.name) $($dependency.version) ====", $source, $dependency.license)
        foreach ($license in $licenses) {
            Add-Content -LiteralPath $notices -Value @('', $license.Name, (Get-Content -LiteralPath $license.FullName -Raw))
        }
    }
    $compilerOutput = @(& $Compiler "/DVersion=$version" "/DStage=$stage" "/DOutputDir=$out" (Join-Path $PSScriptRoot 'overlay.iss'))
    $compilerExit = $LASTEXITCODE
    $compilerOutput | Write-Host
    if ($compilerExit) { throw 'Inno Setup compilation failed.' }
    if (-not ($compilerOutput -match ('Compiler engine version: Inno Setup ' + [regex]::Escape($compilerVersion) + '\b'))) {
        throw 'Expected the pinned Inno Setup compiler engine.'
    }

    $stem = "PoE2-Campaign-Overlay-v$version-Windows-x64"
    $setup = Join-Path $out "$stem-Setup.exe"
    if (-not (Test-Path -LiteralPath $setup -PathType Leaf)) { throw 'Installer output is missing.' }
    $zip = Join-Path $out "$stem-Portable.zip"
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip
    $payload = @('Campaign Overlay.exe', 'Getting Started.txt', 'LICENSE.txt', 'THIRD-PARTY-NOTICES.txt', 'BUILD-INFO.txt')
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::OpenRead($zip)
    try {
        if (Compare-Object ($payload | Sort-Object) ($archive.Entries.FullName | Sort-Object)) {
            throw 'Portable package differs from its five-file allowlist.'
        }
    } finally { $archive.Dispose() }
    foreach ($binary in @($setup, (Join-Path $stage 'Campaign Overlay.exe'))) {
        if ((Get-AuthenticodeSignature -LiteralPath $binary).Status -ne 'NotSigned') {
            throw 'Unexpected signing state. Update the release disclosure and verification.'
        }
    }
    Get-FileHash -LiteralPath @($setup, $zip) | ForEach-Object {
        "$($_.Hash.ToLowerInvariant())  $(Split-Path -Leaf $_.Path)"
    } | Set-Content -LiteralPath (Join-Path $out 'SHA256SUMS.txt') -Encoding ascii
    if ($env:GITHUB_OUTPUT) {
        Add-Content -LiteralPath $env:GITHUB_OUTPUT -Value "directory=$out"
    }
    Write-Host "Release assets $out"
} finally {
    Pop-Location
}
