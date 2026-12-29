#requires -Version 7.0
param(
    [string]$Exe = "$PSScriptRoot\..\originpilot.exe",
    [string]$Destination = (Join-Path ([IO.Path]::GetTempPath()) ("OriginPilot-Compose-" + [guid]::NewGuid())),
    [ValidateRange(1,7200)][int]$Timeout = 440
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$binary = (Resolve-Path -LiteralPath $Exe).Path
if (Test-Path -LiteralPath $Destination) { throw 'Choose a fresh test directory.' }
$dir = (New-Item -ItemType Directory -Path $Destination).FullName

function Invoke-ComposeExample([string]$Name, [string[]]$Arguments) {
    $json = & $binary @Arguments --timeout $Timeout
    $code = $LASTEXITCODE
    $json | Set-Content -LiteralPath "$dir\$Name.json" -Encoding utf8
    $receipt = $json | ConvertFrom-Json
    if ($code -ne 0 -or !$receipt.ok) { throw "See $dir\$Name.json" }
    return $receipt
}

foreach ($name in 'compose','peaks','surface') {
    $inputFile = "$PSScriptRoot\..\examples\$name.json"
    $layers = if ($name -eq 'compose') { 2 } else { 1 }
    $job = @('compose',$inputFile,'--out-dir',$dir,'--base-name',$name,'--expect-layers',"$layers")
    $dryRun = Invoke-ComposeExample "$name-plan" ($job + '--dry-run')
    if (!$dryRun.result.dry_run) { throw "Missing plan for $name" }
    $r = Invoke-ComposeExample "$name-result" $job
    if ($r.artifacts.Count -ne 4 -or $r.result.plot_counts.Count -ne $layers) { throw "Incomplete $name" }
    foreach ($file in $r.artifacts) {
        if ((Get-FileHash -LiteralPath "$dir\$($file.file)").Hash -ne $file.sha256) { throw "File changed in $name" }
    }
    $v = $r.result.verification
    switch ($name) {
        'compose' {
            if ($v.steps.model.points -ne 45 -or $v.steps.model.r_squared -lt 0.99 -or
                ($v.plot_counts -join ',') -ne '2,2') { throw 'NLFit or residual plot did not match' }
        }
        'peaks' {
            $locations = $v.steps.pk.peaks.x
            if ($locations.Count -ne 2 -or $locations[0] -ne 2 -or $locations[1] -ne 5.45) {
                throw 'Unexpected peak positions'
            }
        }
        'surface' {
            if ($v.matrix.rows -ne 13 -or $v.matrix.columns -ne 19 -or $v.z.title -ne 'Signal (V)') {
                throw 'Wrong matrix or Z title'
            }
            $check = Invoke-ComposeExample 'inspect-surface' @('inspect',"$dir\surface.opju",'--rows','2')
            $m = $check.result.samples | Where-Object type -eq 'matrix'
            $w = $check.result.samples | Where-Object type -eq 'worksheet'
            if ($m.sampled -ne 2 -or $w.sampled -ne 2 -or $m.values[0][0] -ne $w.columns[2].values[0]) {
                throw 'Matrix and worksheet readback disagree'
            }
        }
    }
    [pscustomobject]@{ Example=$name; Layers=$layers; Audit=$r.audit.status; Project="$dir\$name.opju" }
}
