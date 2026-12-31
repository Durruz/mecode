# Run from Windows PowerShell with Rust MSVC and Node.js installed.
# -SkipTests is for local preview builds only. Never use it for a published release.
param([switch]$SignUpdate, [switch]$CleanStaleCache, [switch]$SkipTests)
$ErrorActionPreference = 'Stop'
if ($SkipTests -and $SignUpdate) { throw 'A signed update must be tested: remove -SkipTests' }
function Run([string]$program, [string[]]$arguments) {
    & $program @arguments
    if ($LASTEXITCODE -ne 0) { throw "$program exited with $LASTEXITCODE" }
}

Push-Location $PSScriptRoot
try {
    if ($CleanStaleCache -or $env:MECODE_CLEAN_BUILD_CACHE -eq '1') {
        & (Join-Path $PSScriptRoot 'maintain-build-cache.ps1') -Apply
    }
    $version = (Get-Content desktop/tauri.conf.json -Raw | ConvertFrom-Json).version
    if (-not $SkipTests) {
        Run cargo @('test', '--workspace', '--locked')
        Run cargo @('test', '--manifest-path', 'desktop/Cargo.toml', '--locked')
        Get-ChildItem desktop/ui/*.js | ForEach-Object { Run node @('--check', $_.FullName) }
        Run node (@('--test') + @(Get-ChildItem desktop/tests-js/*.test.js | ForEach-Object { $_.FullName }))
    }
    Push-Location desktop
    try {
        Run npm.cmd @('exec', '--yes', '--package', '@tauri-apps/cli@2.13.0', '--', 'tauri', 'build', '--bundles', 'nsis', '--', '--locked')
    } finally { Pop-Location }

    $name = "Mecode_${version}_x64-setup.exe"
    $setup = Get-Item "desktop/target/release/bundle/nsis/$name"
    foreach ($file in @($setup, (Get-Item desktop/target/release/mecode.exe))) {
        if ($file.VersionInfo.ProductVersion -notin @($version, "$version.0")) {
            throw "Unexpected version: $($file.Name) $($file.VersionInfo.ProductVersion)"
        }
    }
    New-Item dist -ItemType Directory -Force | Out-Null
    Copy-Item $setup.FullName "dist/$name" -Force
    $hash = (Get-FileHash "dist/$name" -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $name" | Set-Content "dist/$name.sha256" -Encoding ascii
    if ($hash -ne (Get-FileHash $setup.FullName -Algorithm SHA256).Hash) {
        throw "Installer checksum mismatch"
    }
    if ($SignUpdate) { & (Join-Path $PSScriptRoot 'sign-update.ps1') }
    $installer = Get-Item "dist/$name"
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Mecode\LocalInstallers')
    try { $key.SetValue($name, "$hash|$($installer.FullName)") } finally { $key.Dispose() }
    $installer
} finally { Pop-Location }
