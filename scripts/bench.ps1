param([int]$Seconds=20,[string[]]$Modes=@("idle","active","multi","ui"))
$ErrorActionPreference="Stop"
$exe=(Resolve-Path "$PSScriptRoot\..\dist\rustyWidgets.exe").Path
foreach ($mode in $Modes) {
 $process=Start-Process -FilePath $exe -ArgumentList @('--probe',$mode,($Seconds+5)) -WindowStyle Hidden -PassThru
 Start-Sleep -Seconds 3
 $process.Refresh()
 if ($process.HasExited){throw "Early exit ($mode)"}
 $timer=[Diagnostics.Stopwatch]::StartNew()
 $start=$process.TotalProcessorTime.TotalSeconds
 $memory=@()
 $private=@()
 for($index=0;$index -lt $Seconds;$index++){
 Start-Sleep -Milliseconds 1000
 $process.Refresh()
 $memory+=$process.WorkingSet64/1MB
 $private+=$process.PrivateMemorySize64/1MB
 }
 $cpu=($process.TotalProcessorTime.TotalSeconds-$start)/$timer.Elapsed.TotalSeconds*100
 $timer.Stop()
 $process.WaitForExit()
 [pscustomobject]@{
 Mode=$mode
 Seconds=[Math]::Round($timer.Elapsed.TotalSeconds,1)
 LogicalProcessors=[Environment]::ProcessorCount
 CpuOneCorePct=[Math]::Round($cpu,3)
 CpuTotalPct=[Math]::Round($cpu/[Environment]::ProcessorCount,3)
 WorkingSetMiB=[Math]::Round(($memory|Measure-Object -Average).Average,2)
 PrivateMiB=[Math]::Round(($private|Measure-Object -Average).Average,2)
 PeakSampleMiB=[Math]::Round(($memory|Measure-Object -Maximum).Maximum,2)
 Exit=$process.ExitCode
 Report=(Get-Content -LiteralPath "$env:TEMP\rw-probe-$($process.Id)\result.txt" -Raw)
 }
}

