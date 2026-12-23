# Uruchamia testy okna równolegle, każdy na własnym folderze danych.
param([string[]]$Tests = @('navigation','operations'), [string]$Dirs = '', [int]$Seconds = 60)
$exe = (cargo test --release --no-run --message-format json 2>$null | Where-Object { $_ -match '"executable":"' } | ForEach-Object { ($_ | ConvertFrom-Json).executable } | Select-Object -Last 1)
if (-not $exe) { cargo test --release --no-run --message-format short; exit 1 }
$env:EXPLORER_SPEED_DIRS = $Dirs
# Testy cofania zostawiają w Koszu własne pliki. Usuwa tylko te, których
# pierwotna ścieżka leżała w podanym katalogu testowym.
function Clear-TestBin([string]$Root) {
    if ((Split-Path -Leaf $Root) -cnotmatch '^explorer-test-[a-f0-9]{32}$') { throw "To nie katalog testowy: $Root" }
    $sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    $bin = Join-Path ([IO.Path]::GetPathRoot($Root)) "`$Recycle.Bin\$sid"
    foreach ($info in (Get-ChildItem -LiteralPath $bin -Force -Filter '$I*' -ErrorAction SilentlyContinue)) {
        $bytes = [IO.File]::ReadAllBytes($info.FullName)
        if ($bytes.Length -lt 30) { continue }
        $path = [Text.Encoding]::Unicode.GetString($bytes, 28, $bytes.Length - 28).TrimEnd([char]0)
        if (-not $path.StartsWith("$Root\", [StringComparison]::OrdinalIgnoreCase)) { continue }
        $file = Join-Path $bin ('$R' + $info.Name.Substring(2))
        if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file -Recurse -Force }
        Remove-Item -LiteralPath $info.FullName -Force
    }
}
$jobs = foreach ($t in $Tests) {
    $root = & "$PSScriptRoot\test_workspace.ps1" -Large
    $env:EXPLORER_TEST_ROOT = $root
    $log = Join-Path $env:TEMP "pliki-$($t -replace ':','_')-$PID"
    $p = Start-Process $exe "smoke::$t --ignored --nocapture" -PassThru -NoNewWindow -RedirectStandardOutput "$log.out" -RedirectStandardError "$log.err"
    $null = $p.Handle
    [pscustomobject]@{ Name=$t; Process=$p; Root=$root; Log=$log }
}
$failed = 0
$end = (Get-Date).AddSeconds($Seconds)
foreach ($j in $jobs) {
    if (-not $j.Process.WaitForExit([Math]::Max(1, ($end - (Get-Date)).TotalMilliseconds))) { $j.Process.Kill(); $j.Process.WaitForExit() }
    "== $($j.Name): kod $($j.Process.ExitCode)"
    Get-Content "$($j.Log).out","$($j.Log).err" -Encoding UTF8 | Where-Object { $_ -match '\S' -and $_ -notmatch '^(running|test result)' }
    if ($j.Process.ExitCode) { $failed = 1 }
    Remove-Item "$($j.Log).out","$($j.Log).err"
    & "$PSScriptRoot\test_workspace.ps1" -Clean $j.Root
    Clear-TestBin $j.Root
}
exit $failed