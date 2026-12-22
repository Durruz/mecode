# Destructive installer smoke test: disposable GitHub-hosted Windows VM only.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !$IsWindows) {
    throw 'Only run on an ephemeral GitHub-hosted Windows runner.'
}
$profilePath = Join-Path $env:APPDATA 'mecode'
$installDir = Join-Path $env:LOCALAPPDATA 'Mecode'
$exe = Join-Path $installDir 'mecode.exe'
$uninstaller = Join-Path $installDir 'uninstall.exe'
$protocol = 'HKCU:\Software\Classes\dev.mecode.desktop'
$registration = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Mecode'
$programs = [Environment]::GetFolderPath('Programs')
$links = @("$programs\Mecode\Mecode.lnk", "$programs\Mecode.lnk")
foreach ($path in @($profilePath, $installDir, $protocol, $registration) + $links) {
    if (Test-Path -LiteralPath $path) { throw "Not a clean machine: $path" }
}
function Run-Setup([string]$path, [string[]]$options) {
    $process = Start-Process -FilePath $path -ArgumentList $options -Wait -PassThru
    if ($process.ExitCode -ne 0) { throw "$path exited $($process.ExitCode)" }
}
function Check-Installation([string]$version) {
    $actual = (Get-Item $exe).VersionInfo.ProductVersion
    if ($actual -notin @($version, "$version.0")) { throw "Unexpected app version $actual" }
    if ((Get-ItemPropertyValue $registration DisplayVersion) -ne $version) { throw 'Incorrect installed version' }
    if ((Get-ItemPropertyValue $protocol InstallPath) -ne $exe) { throw 'Protocol target mismatch' }
    $shortcut = $links | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (!$shortcut -or (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut).TargetPath -ne $exe) {
        throw 'Missing or invalid Start menu shortcut'
    }
    Write-Host "Installed $actual; registration, protocol and shortcut verified"
}
$stable = Join-Path $env:RUNNER_TEMP 'Mecode_0.10.0_x64-setup.exe'
Invoke-WebRequest 'https://github.com/Durruz/mecode/releases/download/v0.10.0/Mecode_0.10.0_x64-setup.exe' -OutFile $stable
if ((Get-FileHash $stable).Hash -ne '6c94308c18d540397c318fab8d654a6d76d45c1f091abd984e21576385f7b75b') { throw 'Unexpected stable installer SHA-256' }
$version = (Get-Content 'desktop/tauri.conf.json' -Raw | ConvertFrom-Json).version
$candidate = (Get-Item -LiteralPath "desktop/target/release/bundle/nsis/Mecode_${version}_x64-setup.exe").FullName
Write-Host "Candidate SHA-256: $((Get-FileHash $candidate).Hash)"
Run-Setup $stable @('/S')
Check-Installation '0.10.0'
# Sentinels test the installer, not application-level migration. Never launch agents.
$room = Join-Path $profilePath 'rooms\abcd00004000'
New-Item -ItemType Directory -Path "$room\attachments" -Force | Out-Null
$fixtures = @{
    "$profilePath\preferences.json" = '{"auto_title_rooms":false}'
    "$room\room.json" = '{"id":"abcd00004000","title":"Тест обновления"}'
    "$room\messages.jsonl" = '{"seq":1,"text":"Привет"}'
    "$room\attachments\sample.txt" = 'Attachment sentinel'
}
$hashes = @{}
foreach ($path in $fixtures.Keys) {
    Set-Content -LiteralPath $path -Value $fixtures[$path] -Encoding utf8
    $hashes[$path] = (Get-FileHash $path).Hash
}
function Check-Profile {
    foreach ($path in $hashes.Keys) {
        if ((Get-FileHash $path).Hash -ne $hashes[$path]) { throw "Changed profile file: $path" }
    }
    Write-Host 'Profile hashes match'
}
Run-Setup $candidate @('/S', '/UPDATE')
Check-Installation $version
Check-Profile
Run-Setup $uninstaller @('/S')
foreach ($path in @($exe, $registration, $protocol) + $links) {
    if (Test-Path -LiteralPath $path) { throw "Uninstall left $path" }
}
Check-Profile
