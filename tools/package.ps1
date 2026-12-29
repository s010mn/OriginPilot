#requires -Version 7.0
param([string]$Destination = "$PSScriptRoot\..\dist")
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root 'target\release\origin2027.exe'
$versionLine = & $exe --version
if ($LASTEXITCODE -ne 0 -or $versionLine -notmatch '^origin2027 ([0-9.]+)$') { throw "Unexpected version $versionLine" }
$name = "OriginPilot-$($Matches[1])-windows-x64"
$stage = Join-Path $Destination $name
$zip = "$stage.zip"
if ((Test-Path -LiteralPath $stage) -or (Test-Path -LiteralPath $zip) -or (Test-Path -LiteralPath "$zip.sha256")) { throw 'Choose a fresh package directory.' }
New-Item -ItemType Directory -Path $stage | Out-Null
Copy-Item -LiteralPath $exe -Destination $stage
Copy-Item -LiteralPath $exe -Destination (Join-Path $stage 'originpilot.exe')
foreach ($item in @('README.md','CHANGELOG.md','tools\compose.ps1','docs\COMPOSE.md','docs\TRIALS.md','examples\compose.json','examples\relaxation.csv','examples\peaks.json','examples\spectrum.csv','examples\surface.json','examples\field.csv','docs\RESEARCH.md','docs\calibration.png','docs\revision.png','examples\calibration.csv','tools\science.ps1','docs\COMPARISON.md','docs\COMPATIBILITY.md','docs\demo.png','docs\comparison.png','examples\batch.json','examples\demo.csv','examples\curve.py','skills\originpilot\SKILL.md','skills\originpilot\agents\openai.yaml','tools\smoke.ps1','tools\benchmark.ps1')) {
    $target = Join-Path $stage $item
    New-Item -Force -ItemType Directory -Path (Split-Path -Parent $target) | Out-Null
    Copy-Item -LiteralPath (Join-Path $root $item) -Destination $target
}
$skillDir = Join-Path $stage 'skills\originpilot'
$references = New-Item -ItemType Directory -Path "$skillDir\references"
Copy-Item -LiteralPath "$stage\docs\COMPOSE.md" -Destination $references.FullName
Copy-Item -LiteralPath "$stage\examples" -Destination $skillDir -Recurse
$bench = Join-Path $stage 'benchmarks'
New-Item -ItemType Directory -Path $bench | Out-Null
foreach ($item in @('check_calibration.py','compare_png.py','wave.py','initial.json','release.json')) {
    Copy-Item -LiteralPath (Join-Path $root "benchmarks\$item") -Destination $bench
}
Copy-Item -LiteralPath (Join-Path $root 'benchmarks\png') -Destination $bench -Recurse
Compress-Archive -LiteralPath $stage -DestinationPath $zip -CompressionLevel Optimal
$hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $zip).Hash.ToLowerInvariant()
"$hash  $name.zip" | Set-Content -Encoding ascii -LiteralPath "$zip.sha256"
Get-Item -LiteralPath $zip,"$zip.sha256" | Select-Object FullName,Length
