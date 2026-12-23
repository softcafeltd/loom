param(
    [Parameter(Mandatory)][string]$Program,
    [int]$Runs = 5,
    [int]$IdleSeconds = 8
)

$ErrorActionPreference = 'Stop'
$megabyte = 1024 * 1024
$program = (Resolve-Path $Program).Path
$folder = Join-Path $env:LOCALAPPDATA "Temp\loom-measure-$PID"
New-Item -ItemType Directory $folder | Out-Null

function Remove-VaultKey {
    $hash = [Security.Cryptography.SHA256]::Create()
    $digest = $hash.ComputeHash([Text.Encoding]::UTF8.GetBytes("\\?\$folder"))
    $account = -join ($digest[0..15] | ForEach-Object { $_.ToString('x2') })
    cmdkey "/delete:$account.com.softcafesolution.loom" | Out-Null
}

function Measure-Launch {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $process = Start-Process $program -ArgumentList '--data-dir', "`"$folder`"" -PassThru
    try {
        while (-not $process.HasExited -and $process.MainWindowHandle -eq 0) {
            if ($watch.Elapsed.TotalSeconds -gt 30) { throw 'no window after 30 seconds' }
            Start-Sleep -Milliseconds 5
            $process.Refresh()
        }
        if ($process.HasExited) { throw "the program ended with code $($process.ExitCode)" }
        $window = $watch.ElapsedMilliseconds
        Start-Sleep -Seconds $IdleSeconds
        $process.Refresh()
        $busy = $process.TotalProcessorTime
        Start-Sleep -Seconds 3
        $process.Refresh()
        [pscustomobject]@{
            WindowMs      = $window
            WorkingSetMB  = [math]::Round($process.WorkingSet64 / $megabyte, 1)
            PrivateMB     = [math]::Round($process.PrivateMemorySize64 / $megabyte, 1)
            IdleCpuMs     = [math]::Round(($process.TotalProcessorTime - $busy).TotalMilliseconds, 1)
        }
    }
    finally {
        if (-not $process.HasExited) {
            $process.CloseMainWindow() | Out-Null
            if (-not $process.WaitForExit(5000)) { $process.Kill() }
        }
    }
}

try {
    "Program size: {0:N1} MB" -f ((Get-Item $program).Length / $megabyte)
    1..$Runs | ForEach-Object { Measure-Launch } | Format-Table | Out-String
}
finally {
    Remove-VaultKey
    Remove-Item -Recurse -Force $folder
}
