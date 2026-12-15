#Requires -Version 5.1
[CmdletBinding()]
param(
    [string]$OutputDirectory = '',
    [switch]$IncludeOptionalTests
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
$previousFlags = $env:RUSTFLAGS
$stage = $null

function Assert-NativeSuccess([string]$Step) {
    if ($LASTEXITCODE -ne 0) { throw "$Step failed (exit $LASTEXITCODE)" }
}

try {
    Push-Location $repoRoot
    $dirty = @(& git status --porcelain --untracked-files=normal)
    Assert-NativeSuccess 'Git status'
    if ($dirty.Count -gt 0) { throw 'Commit source changes before packaging: the source archive must match the binary.' }

    $manifest = Get-Content -LiteralPath 'Cargo.toml' -Raw
    $match = [regex]::Match($manifest, '(?m)^version\s*=\s*"([^"]+)"')
    if (-not $match.Success) { throw 'Cannot read package version' }
    $version = $match.Groups[1].Value
    if (-not $OutputDirectory) { $OutputDirectory = Join-Path $repoRoot 'dist' }
    elseif (-not [IO.Path]::IsPathRooted($OutputDirectory)) { $OutputDirectory = Join-Path $repoRoot $OutputDirectory }
    $OutputDirectory = [IO.Path]::GetFullPath($OutputDirectory)
    New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null

    $env:RUSTFLAGS = ($previousFlags + ' -C target-feature=+crt-static').Trim()
    if ($IncludeOptionalTests) {
        if (-not $env:QUICKSAVE_TEST_IMAGE -or -not $env:QUICKSAVE_TEST_SAVE_ROOT) {
            throw 'Set QUICKSAVE_TEST_IMAGE and QUICKSAVE_TEST_SAVE_ROOT for optional read-only tests.'
        }
        & cargo test --locked --offline -- --include-ignored
    } else {
        & cargo test --locked --offline
    }
    Assert-NativeSuccess 'Tests'
    & cargo build --release --locked --offline
    Assert-NativeSuccess 'Release build'

    # This intentionally invalid configuration stops the worker before any
    # provider inspection, game image scanning, or hooks can run in the test host.
    $smoke = Join-Path $repoRoot 'target\loader-smoke'
    New-Item -ItemType Directory -Force -Path $smoke | Out-Null
    Copy-Item -LiteralPath 'target\release\quicksave_ring.dll' -Destination $smoke -Force
    [IO.File]::WriteAllText((Join-Path $smoke 'quicksave_ring.ini'), 'key=INVALID')
    $hostPath = Join-Path $smoke 'loader_smoke.exe'
    $rustArgs = @('--edition=2024', '-C', 'target-feature=+crt-static', 'tools/loader_smoke.rs', '-o', $hostPath)
    if ($env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER) {
        $rustArgs += @('-C', ('linker=' + $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER))
    }
    & rustc @rustArgs
    Assert-NativeSuccess 'Loader host build'
    $smokeDll = Join-Path $smoke 'quicksave_ring.dll'
    & $hostPath $smokeDll
    Assert-NativeSuccess 'Small-stack thread notifications'
    & $hostPath $smokeDll small-load
    Assert-NativeSuccess 'Small-stack DLL load'

    $sourceZip = Join-Path $OutputDirectory "rotating-quicksave-v$version-source.zip"
    $runtimeZip = Join-Path $OutputDirectory "rotating-quicksave-v$version-win64.zip"
    $dll = Join-Path $OutputDirectory 'quicksave_ring.dll'
    & git archive --format=zip --output=$sourceZip HEAD
    Assert-NativeSuccess 'Source archive'
    Copy-Item -LiteralPath 'target\release\quicksave_ring.dll' -Destination $dll -Force

    $stage = Join-Path $OutputDirectory ('.stage-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $stage | Out-Null
    foreach ($name in @('quicksave_ring.ini', 'quicksave_ring.wav', 'README.md', 'LICENSE', 'NOTICE.md', 'THIRD_PARTY_NOTICES.md', 'CONFIGURATION.md')) {
        Copy-Item -LiteralPath (Join-Path $repoRoot $name) -Destination $stage
    }
    Copy-Item -LiteralPath $dll -Destination $stage
    Copy-Item -LiteralPath (Join-Path $repoRoot 'LICENSES') -Destination $stage -Recurse
    Expand-Archive -LiteralPath $sourceZip -DestinationPath (Join-Path $stage 'source')
    # CreateFromDirectory includes dotfiles in the corresponding source.
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    if (Test-Path -LiteralPath $runtimeZip) { Remove-Item -LiteralPath $runtimeZip }
    [IO.Compression.ZipFile]::CreateFromDirectory($stage, $runtimeZip, [IO.Compression.CompressionLevel]::Optimal, $false)

    $sums = foreach ($asset in @($dll, $runtimeZip, $sourceZip)) {
        (Get-FileHash -LiteralPath $asset -Algorithm SHA256).Hash.ToLowerInvariant() + '  ' + [IO.Path]::GetFileName($asset)
    }
    [IO.File]::WriteAllLines((Join-Path $OutputDirectory 'SHA256SUMS.txt'), $sums)
    Get-ChildItem -LiteralPath $OutputDirectory -File | Select-Object Name, Length
} finally {
    $env:RUSTFLAGS = $previousFlags
    if ($stage -and (Test-Path -LiteralPath $stage)) {
        # Verify the exact absolute directory before recursive removal.
        $stagePath = [IO.Path]::GetFullPath($stage)
        $outputPrefix = [IO.Path]::GetFullPath($OutputDirectory).TrimEnd('\') + '\'
        if (-not $stagePath.StartsWith($outputPrefix, [StringComparison]::OrdinalIgnoreCase)) {
            throw 'Refusing to clean a staging directory outside the release output directory.'
        }
        Remove-Item -LiteralPath $stagePath -Recurse -Force
    }
    Pop-Location
}
