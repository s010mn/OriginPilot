#requires -Version 7.0
param(
    [string]$Exe = "$PSScriptRoot\..\target\release\origin2027.exe",
    [ValidateRange(1,100)][int]$Trials = 5
)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$exePath = (Resolve-Path -LiteralPath $Exe).Path
$csv = Join-Path $PSScriptRoot '..\examples\demo.csv'
$dir = Join-Path ([IO.Path]::GetTempPath()) ("OriginPilot-bench-" + [guid]::NewGuid())
$records = foreach ($i in 1..$Trials) {
    $cmd = @('plot',$csv,'--x','time','--y','reference','response','--kind','line-symbol','--out-dir',$dir,'--base-name',"demo$i",'--expect-layers','1','--xlabel','时间 (s)','--ylabel','响应量','--reuse')
    $times = foreach ($cached in $false,$true) {
        $timer = [Diagnostics.Stopwatch]::StartNew()
        $json = & $exePath @cmd
        $timer.Stop()
        $r = $json | ConvertFrom-Json
        if ($LASTEXITCODE -ne 0 -or !$r.ok -or $r.result.replayed -ne $cached -or $r.result.verified_rows -ne 9 -or $r.artifacts.Count -ne 4 -or ($r.result.plot_counts -join ',') -ne '2') { throw "Failed $json" }
        if (!$cached) { $id = $r.run_id }
        if ($id -ne $r.run_id) { throw 'Mismatched run' }
        $timer.Elapsed.TotalMilliseconds
    }
    [pscustomobject]@{ trial=$i; render_ms=[math]::Round($times[0],2); reuse_ms=[math]::Round($times[1],2); ratio=[math]::Round($times[0]/$times[1],2) }
}
[pscustomobject]@{ dir=$dir; trials=@($records) } | ConvertTo-Json -Depth 4
