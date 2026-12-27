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
$hash = (Get-FileHash -LiteralPath $installer.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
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
    $ErrorActionPreference = 'Continue'
    $null = npm.cmd exec --offline --yes --package '@tauri-apps/cli@2.13.0' -- tauri signer sign --app-version $version $installer.FullName 2>&1
    $signed = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    if ($signed -ne 0) {throw 'Failed to sign the update with the cached Tauri CLI'}
} finally {
    $ErrorActionPreference = 'Stop'
    $env:TAURI_SIGNING_PRIVATE_KEY = $original
    $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = $previousPassword
    if ($null -ne $encoded) {[Array]::Clear($encoded,0,$encoded.Length)}
}
$signature = [IO.File]::ReadAllText("$($installer.FullName).sig").Trim()
if (!$signature -or (Get-FileHash -LiteralPath $installer.FullName).Hash -ne $hash) {throw 'Invalid signing output'}
$meta = [ordered]@{
    version = $version
    notes = "Mecode $version - https://github.com/Durruz/mecode/releases/tag/v$version"
    pub_date = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')
    platforms = @{
        'windows-x86_64' = @{
            signature = $signature
            url = "https://github.com/Durruz/mecode/releases/download/v$version/$name"
        }
    }
}
$dir = $installer.DirectoryName
[IO.File]::WriteAllText((Join-Path $dir 'latest.json'),($meta | ConvertTo-Json -Depth 6),[Text.UTF8Encoding]::new($false))
"$hash  $name" | Set-Content -LiteralPath "$($installer.FullName).sha256" -Encoding ASCII
$previous = $env:MECODE_VERIFY_RELEASE
try {
    $env:MECODE_VERIFY_RELEASE = $dir
    cargo test --manifest-path "$PSScriptRoot/desktop/Cargo.toml" --locked check_signed_release -- --ignored
    if ($LASTEXITCODE -ne 0) {throw 'The packaged update failed verification'}
} finally { $env:MECODE_VERIFY_RELEASE = $previous }
Write-Output "Verified Mecode $version, SHA-256 $hash"
