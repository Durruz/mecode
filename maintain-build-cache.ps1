# Optional maintenance for THIS checkout, never for a project opened in Mecode.
[CmdletBinding(SupportsShouldProcess=$true)]
param([switch]$Apply, [ValidateRange(1,3650)][int]$OlderThanDays=30)
$ErrorActionPreference='Stop'
$root=(Get-Item -LiteralPath $PSScriptRoot).FullName
if (!(Test-Path -LiteralPath (Join-Path $root 'desktop/tauri.conf.json') -PathType Leaf)) { throw 'Expected Mecode sources' }
function Test-MecodeBuildActive {
    return [bool](Get-Process -Name cargo,rustc -ErrorAction SilentlyContinue)
}
if ($Apply -and (Test-MecodeBuildActive)) {throw 'Close other Cargo builds first.'}
$cutoff=[DateTime]::UtcNow.AddDays(-$OlderThanDays)
foreach($base in 'target','desktop\target'){
    $cargoDir=Join-Path $root $base
    $tag=Join-Path $cargoDir 'CACHEDIR.TAG'
    if (!(Test-Path -LiteralPath $tag -PathType Leaf)) {continue}
    if ((Get-Content -LiteralPath $tag -TotalCount 1) -cne 'Signature: 8a477f597d28d172789f06886806bc55') {continue}
    $debug=Join-Path $cargoDir 'debug'
    if (!(Test-Path -LiteralPath $debug -PathType Container)) {continue}
    foreach($part in 'build','incremental'){
        $dir=Join-Path $debug $part
        if (!(Test-Path -LiteralPath $dir -PathType Container)) {continue}
        $allowed=@("$root\target\debug\build","$root\target\debug\incremental","$root\desktop\target\debug\build","$root\desktop\target\debug\incremental")
        if ((Resolve-Path -LiteralPath $dir).ProviderPath -cnotin $allowed) { throw 'Unexpected cache directory' }
        $current=Get-Item -LiteralPath $dir -Force
        while($current.FullName -cne $root){
            if (!$current -or $current.Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'Cache must be inside this checkout without junctions'}
            $current=$current.Parent
        }
        foreach($entry in Get-ChildItem -LiteralPath $dir -Force -Directory){
            if($entry.LastWriteTimeUtc -ge $cutoff -or ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint)){continue}
            $path=(Resolve-Path -LiteralPath $entry.FullName).ProviderPath
            if ((Split-Path -LiteralPath $path) -cne $dir -or $entry.Name -notmatch '^[a-zA-Z0-9_.-]+-[a-zA-Z0-9]{6,}$'){continue}
            $files=@(Get-ChildItem -LiteralPath $path -Recurse -Force)
            if ($files | Where-Object {($_.Attributes -band [IO.FileAttributes]::ReparsePoint) -or $_.LastWriteTimeUtc -ge $cutoff} | Select-Object -First 1){continue}
            $bytes=($files | Where-Object {!$_.PSIsContainer} | Measure-Object -Property Length -Sum).Sum
            Write-Output ("{0}  {1:N1} MiB" -f $path,($bytes/1MB))
            if ($Apply -and $PSCmdlet.ShouldProcess($path,'Remove stale generated Cargo cache')){
                if ((Test-MecodeBuildActive) -or (Resolve-Path -LiteralPath $path).ProviderPath -cne $path){throw 'Build started or path changed'}
                Remove-Item -LiteralPath $path -Recurse -Force
            }
        }
    }
}
