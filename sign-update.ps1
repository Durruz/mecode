# Run only on a trusted Windows release host after building the installer.
[CmdletBinding()]
param(
    [string]$Directory,
    # Folder with updater.dpapi and updater.key.pub. A packaged app such as Codex keeps its own copy of
    # %LOCALAPPDATA% under Packages\<app>\LocalCache\Local, so a key created there has to be named explicitly.
    [string]$KeyDirectory = (Join-Path $env:LOCALAPPDATA 'MecodeRelease')
)
$ErrorActionPreference = 'Stop'
# Under "powershell -File" Windows PowerShell 5.1 leaves $PSScriptRoot empty in parameter defaults.
if (!$Directory) { $Directory = Join-Path $PSScriptRoot 'dist' }
$config = Get-Content -LiteralPath "$PSScriptRoot/desktop/tauri.conf.json" -Raw | ConvertFrom-Json
$version = $config.version
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Expected a stable version' }
$name = "Mecode_${version}_x64-setup.exe"
$installer = Get-Item -LiteralPath (Join-Path $Directory $name)
if ($installer.VersionInfo.ProductVersion -notin @($version, "$version.0")) {throw 'Installer version mismatch'}
# The images for Linux come from GitHub Actions. They are signed when they lie next to the installer.
$packages = [ordered]@{ 'windows-x86_64' = $installer }
foreach ($machine in 'x86_64', 'aarch64') {
    $image = Join-Path $Directory "Mecode_${version}_$machine.AppImage"
    if (Test-Path -LiteralPath $image) { $packages["linux-$machine"] = Get-Item -LiteralPath $image }
}
$hashes = @{}
foreach ($target in $packages.Keys) {
    $hashes[$target] = (Get-FileHash -LiteralPath $packages[$target].FullName -Algorithm SHA256).Hash.ToLowerInvariant()
}
$encoded = $null
$original = $env:TAURI_SIGNING_PRIVATE_KEY
$previousPassword = $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD
try {
    if (!$original) {
        $pub = [IO.File]::ReadAllText((Join-Path $KeyDirectory 'updater.key.pub')).Trim()
        if ($pub -cne $config.plugins.updater.pubkey) {throw 'Updater public key mismatch'}
        Add-Type -AssemblyName System.Security
        $encoded = [Security.Cryptography.ProtectedData]::Unprotect(
            [IO.File]::ReadAllBytes((Join-Path $KeyDirectory 'updater.dpapi')),
            $null, [Security.Cryptography.DataProtectionScope]::CurrentUser)
        $env:TAURI_SIGNING_PRIVATE_KEY = [Text.Encoding]::UTF8.GetString($encoded).Trim()
        $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ''
    }
    # The signing key is never passed on the command line.
    # Windows PowerShell 5.1 turns redirected stderr into a terminating error under 'Stop'; the exit code decides here.
    foreach ($package in $packages.Values) {
        $ErrorActionPreference = 'Continue'
        $null = npm.cmd exec --offline --yes --package '@tauri-apps/cli@2.13.0' -- tauri signer sign --app-version $version $package.FullName 2>&1
        $signed = $LASTEXITCODE
        $ErrorActionPreference = 'Stop'
        if ($signed -ne 0) {throw "Failed to sign $($package.Name) with the cached Tauri CLI"}
    }
} finally {
    $ErrorActionPreference = 'Stop'
    $env:TAURI_SIGNING_PRIVATE_KEY = $original
    $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = $previousPassword
    if ($null -ne $encoded) {[Array]::Clear($encoded,0,$encoded.Length)}
}
$platforms = [ordered]@{}
foreach ($target in $packages.Keys) {
    $package = $packages[$target]
    $signature = [IO.File]::ReadAllText("$($package.FullName).sig").Trim()
    if (!$signature -or (Get-FileHash -LiteralPath $package.FullName).Hash -ne $hashes[$target]) {throw "Invalid signing output for $($package.Name)"}
    $platforms[$target] = @{
        signature = $signature
        url = "https://github.com/Durruz/mecode/releases/download/v$version/$($package.Name)"
    }
}
$meta = [ordered]@{
    version = $version
    notes = "Mecode $version - https://github.com/Durruz/mecode/releases/tag/v$version"
    pub_date = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')
    platforms = $platforms
}
$dir = $installer.DirectoryName
[IO.File]::WriteAllText((Join-Path $dir 'latest.json'),($meta | ConvertTo-Json -Depth 6),[Text.UTF8Encoding]::new($false))
foreach ($target in $packages.Keys) {
    "$($hashes[$target])  $($packages[$target].Name)" | Set-Content -LiteralPath "$($packages[$target].FullName).sha256" -Encoding ASCII
}
$previous = $env:MECODE_VERIFY_RELEASE
try {
    $env:MECODE_VERIFY_RELEASE = $dir
    cargo test --manifest-path "$PSScriptRoot/desktop/Cargo.toml" --locked check_signed_release -- --ignored
    if ($LASTEXITCODE -ne 0) {throw 'The packaged update failed verification'}
} finally { $env:MECODE_VERIFY_RELEASE = $previous }
foreach ($target in $packages.Keys) { Write-Output "Verified Mecode $version for $target, SHA-256 $($hashes[$target])" }
