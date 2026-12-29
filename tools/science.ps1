#requires -Version 7.0
param(
    [string]$Exe = "$PSScriptRoot\..\originpilot.exe",
    [string]$Destination = (Join-Path ([IO.Path]::GetTempPath()) ("OriginPilot-OLS-" + [guid]::NewGuid())),
    [ValidateRange(1,7200)][int]$Timeout = 440
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$binary = (Resolve-Path -LiteralPath $Exe).Path
$source = (Resolve-Path -LiteralPath "$PSScriptRoot\..\examples\calibration.csv").Path
if (Test-Path -LiteralPath $Destination) { throw 'Choose a fresh test directory.' }
$dir = (New-Item -ItemType Directory -Path $Destination).FullName
$sourceHash = (Get-FileHash -LiteralPath $source).Hash

function Invoke-FigureStep([string]$Name, [string[]]$Arguments) {
    $result = & $binary @Arguments --timeout $Timeout
    $code = $LASTEXITCODE
    $result | Set-Content -LiteralPath "$dir\$Name.json" -Encoding utf8
    $r = $result | ConvertFrom-Json
    if ($code -ne 0 -or !$r.ok) { throw "See $dir\$Name.json" }
    if ($r.result.plot_counts -join ',' -ne '6,3') { throw "Unexpected $Name layers" }
    if ($r.command -ne 'inspect') {
        if ($r.artifacts.Count -ne 4) { throw "Missing $Name artifact" }
        foreach ($artifact in $r.artifacts) {
            if ((Get-FileHash -LiteralPath (Join-Path $r.result.out_dir $artifact.file)).Hash -ne $artifact.sha256) {
                throw "Artifact hash mismatch in $Name"
            }
        }
    }
    return $r
}

$fit = Invoke-FigureStep 'fit' @('calibrate', $source, '--x', 'concentration', '--y', 'A', 'B',
    '--yerr','A_sd','B_sd','--xlabel','Concentration (mg/L)','--ylabel','Signal (mV)',
    '--residual-label','Residual (mV)','--out-dir',"$dir\initial",'--base-name','calibration')
$v = $fit.result.verification
if ($v.error_bars.caps -ne 52 -or $v.verified_rows -ne 13 -or $v.verified_columns -ne 10 -or $v.native_ols.Count -ne 2) {
    throw 'Calibration readback is incomplete'
}
$project = "$dir\initial\calibration.opju"
$before = (Get-FileHash -LiteralPath $project).Hash
$before | Set-Content -LiteralPath "$dir\before.sha256" -Encoding ascii
$title = 'Observed - fit (mV)'
$edit = Invoke-FigureStep 'edit' @('revise',$project,'--layer','2','--ylabel',$title,
    '--out-dir',"$dir\revision",'--base-name','revision')
if ($before -ne (Get-FileHash -LiteralPath $project).Hash -or
    $before -ne $edit.result.verification.source_sha256 -or
    $sourceHash -ne (Get-FileHash -LiteralPath $source).Hash) { throw 'Input changed' }
$check = Invoke-FigureStep 'inspect' @('inspect',"$dir\revision\revision.opju")
$layers = $check.result.graphs[0].layers
if ($layers[1].y.title -ne $title -or $layers[0].y.title -ne 'Signal (mV)' -or
    $check.result.sheets.Count -ne 2 -or $edit.result.verification.worksheets_checked -ne 2) {
    throw 'Revision verification failed'
}
"OK $dir"
"Inspect both images for overlaps. Audit status $($fit.audit.status) / $($edit.audit.status)."
