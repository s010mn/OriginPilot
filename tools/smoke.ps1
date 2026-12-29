#requires -Version 7.0
param(
    [string]$Exe = "$PSScriptRoot\..\target\release\origin2027.exe",
    [string]$Destination = (Join-Path ([IO.Path]::GetTempPath()) ("OriginPilot-" + [guid]::NewGuid())),
    [switch]$AllKinds
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$exePath = (Resolve-Path -LiteralPath $Exe).Path
$examples = Join-Path $PSScriptRoot '..\examples'
$csv = Join-Path $examples 'demo.csv'
if (Test-Path -LiteralPath $Destination) { throw 'Choose a fresh test directory.' }
$dir = (New-Item -ItemType Directory -Path $Destination).FullName

function Invoke-OriginTest([int]$ExpectedCode, [string[]]$Arguments) {
    $json = & $exePath @Arguments
    $code = $LASTEXITCODE
    $r = $json | ConvertFrom-Json
    if ($code -ne $ExpectedCode -or $r.exit_code -ne $code -or $r.ok -ne ($code -eq 0)) {
        throw "Unexpected result ($code) $json"
    }
    if ($r.result.origin_pid) {
        $instance = Get-Process -Id $r.result.origin_pid -ErrorAction SilentlyContinue
        if ($instance -and !$instance.WaitForExit(10000)) { throw "Private instance still running ($($instance.Id))" }
    }
    return $r
}

function Test-OriginFiles($receipt) {
    if (($receipt.artifacts.kind | Sort-Object) -join ',' -ne 'opju,pdf,png,svg') { throw 'Incomplete export' }
    foreach ($file in $receipt.artifacts) {
        $path = Join-Path $dir $file.file
        if ((Get-FileHash -LiteralPath $path).Hash -ne $file.sha256) { throw "Digest mismatch $path" }
    }
}
$probe = Invoke-OriginTest 0 @('doctor')
if (!$probe.result.isolated) { throw 'Expected private Origin process' }
$kinds = if ($AllKinds) { 'line-symbol','line','scatter','column' } else { 'line-symbol' }
foreach ($kind in $kinds) {
    $name = "曲线 $kind"
    $cmd = @('plot',$csv,'--x','time','--y','reference','response','--kind',$kind,'--out-dir',$dir,'--base-name',$name,'--expect-layers','1','--xlabel','时间 (s)','--ylabel','响应量')
    $r = Invoke-OriginTest 0 ($cmd + '--reuse')
    if ($r.result.replayed) { throw 'Fresh job expected' }
    $cached = Invoke-OriginTest 0 ($cmd + '--reuse')
    if (!$cached.result.replayed -or $cached.result.origin_pid -or $cached.run_id -ne $r.run_id) { throw 'Expected verified reuse' }
    $changed = Invoke-OriginTest 9 ($cmd + '--reuse' + '--width-mm' + '90')
    if ($changed.error -ne 'reuse_mismatch') { throw 'Changed request was reused' }
    Test-OriginFiles $r
    if ($r.result.verified_rows -ne 9 -or ($r.result.plot_counts -join ',') -ne '2') { throw 'Wrong data' }
    $conflict = Invoke-OriginTest 9 $cmd
    if ($conflict.error -ne 'output_exists') { throw 'Wrong collision response' }
    Test-OriginFiles $r
    $svg = Join-Path $dir "$name.svg"
    $xml = Get-Content -Raw -Encoding utf8 -LiteralPath $svg
    if (!$xml.Contains('Layer0.Plot0') -or !$xml.Contains('Layer0.Plot1')) { throw "$kind SVG lost a series" }
    Write-Output "$name OK ($($r.audit.status))"
}
$base = Join-Path $dir '曲线 line-symbol'
$opened = Invoke-OriginTest 0 @('inspect',"$base.opju")
if ($opened.result.sheets[0].rows -ne 9 -or $opened.result.sheets[0].columns -ne 3 -or ($opened.result.plot_counts -join ',') -ne '2') { throw 'Fresh Origin session did not recover the example' }
$check = Invoke-OriginTest 10 @('audit','--png',"$base.png",'--svg',"$base.svg",'--pdf',"$base.pdf",'--expect-layers','2')
if (!$check.audit.report.counts.LAYER_COUNT_MISMATCH) { throw 'Expected layer count failure' }
$tamper = Join-Path $dir 'copy'
New-Item -ItemType Directory -Path $tamper | Out-Null
Get-ChildItem -LiteralPath $dir -File | Copy-Item -Destination $tamper
$changedFile = Join-Path $tamper "$name.svg"
$bytes = [IO.File]::ReadAllBytes($changedFile)
$bytes[0] = $bytes[0] -bxor 1
[IO.File]::WriteAllBytes($changedFile, $bytes)
$mismatch = Invoke-OriginTest 9 (($cmd | ForEach-Object { if ($_ -eq $dir) { $tamper } else { $_ } }) + '--reuse')
if ($mismatch.error -ne 'reuse_mismatch') { throw 'Modified SVG was reused' }
$custom = Invoke-OriginTest 0 @('run-py','--script-file',(Join-Path $examples 'curve.py'),'--base-name','custom','--out-dir',$dir,'--audit')
Test-OriginFiles $custom
if (($custom.result.plot_counts -join ',') -ne '1') { throw 'Expected one curve' }
Write-Output "OK $dir"
