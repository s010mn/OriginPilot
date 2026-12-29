#requires -Version 7.0
param(
    [string]$Exe = "$PSScriptRoot\..\target\release\origin2027.exe",
    [string]$Destination = (Join-Path ([IO.Path]::GetTempPath()) ("OriginPilot-" + [guid]::NewGuid())),
    [ValidateSet('auto','originpro','pyorigin')][string]$Engine = 'auto',
    [ValidateRange(1,7200)][int]$Timeout = 300,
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
    if ($Arguments[0] -in 'doctor','plot','batch','inspect','run-py') {
        $Arguments += @('--engine',$Engine,'--timeout',"$Timeout")
    }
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
if ($Engine -ne 'auto' -and $probe.result.engine -ne $Engine) { throw 'Backend changed unexpectedly' }
Write-Output "Origin $($probe.result.origin_version) / $($probe.result.engine) / Python $($probe.result.python)"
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
if ($probe.result.engine -eq 'originpro') {
    $custom = Invoke-OriginTest 0 @('run-py','--script-file',(Join-Path $examples 'curve.py'),'--base-name','custom','--out-dir',$dir,'--audit')
    Test-OriginFiles $custom
    if (($custom.result.plot_counts -join ',') -ne '1') { throw 'Expected one curve' }
}
$errors = Invoke-OriginTest 0 @('plot',(Join-Path $examples 'calibration.csv'),'--kind','scatter',
    '--x','concentration','--y','A','B','--yerr','A_sd','B_sd','--out-dir',$dir,'--base-name','errors')
Test-OriginFiles $errors
if ($errors.result.verified_rows -ne 13 -or $errors.result.plot_counts[0] -ne 4 -or
    $errors.result.verification.error_bars.caps -ne 52) { throw 'Wrong Y-error binding' }
Write-Output 'A/B uncertainty pairing and 52 caps OK'
$bundle = Join-Path $dir '多图'
$batchArgs = @('batch',(Join-Path $examples 'batch.json'),'--out-dir',$bundle,'--reuse')
$plan = Invoke-OriginTest 0 ($batchArgs + '--dry-run')
if (!$plan.result.dry_run -or (Test-Path -LiteralPath $bundle)) { throw 'Dry run produced output' }
$batch = Invoke-OriginTest 0 $batchArgs
$jobs = $batch.result.jobs
if ($batch.result.replayed -or $batch.artifacts.Count -ne 8 -or $jobs.Count -ne 2 -or
    $jobs[0].verified_rows -ne 9 -or $jobs[1].verified_rows -ne 9 -or
    $jobs[1].verified_display_rows -ne $jobs[1].plot.display.rows -or
    $jobs[0].plot_counts[0] -ne 2 -or $jobs[1].plot_counts[0] -ne 1) { throw 'Unexpected batch' }
foreach ($item in $batch.artifacts) {
    if ((Get-FileHash -LiteralPath (Join-Path $bundle $item.file)).Hash -ne $item.sha256) { throw "Bad file $($item.file)" }
}
$again = Invoke-OriginTest 0 $batchArgs
if (!$again.result.replayed -or $again.result.origin_pid -or $again.run_id -ne $batch.run_id) { throw 'Failed batch reuse' }
$scan = Invoke-OriginTest 0 @('scan',"$bundle/overview.png","$bundle/detail.png")
if ($scan.result.total -ne 2 -or $scan.result.files[0].width -ne 2400) { throw 'Unexpected scan' }
$batchCopy = Join-Path $dir 'batch-copy'
Copy-Item -LiteralPath $bundle -Destination $batchCopy -Recurse
[IO.File]::AppendAllText("$batchCopy/detail.svg",' ')
$bad = Invoke-OriginTest 9 @('batch',(Join-Path $examples 'batch.json'),'--out-dir',$batchCopy,'--reuse')
if ($bad.error -ne 'reuse_mismatch') { throw 'Modified batch reused' }
Write-Output 'Batch, replay, tamper detection and PNG scan OK'
Write-Output "OK $dir"
