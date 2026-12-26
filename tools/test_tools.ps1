$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
$previous = $env:EXPLORER_TEST_ROOT
try {
    $root = .\tools\test_workspace.ps1 -Large
    $env:EXPLORER_TEST_ROOT = $root
    ffmpeg -v error -f lavfi -i testsrc2=size=640x480 -frames:v 1 "$root\test.png"
    if ($LASTEXITCODE) { throw 'png' }
    ffmpeg -v error -f lavfi -i testsrc2=size=320x240 -t 2 -c:v libx264 "$root\test.mp4"
    if ($LASTEXITCODE) { throw 'video' }
    cargo test --release --locked toolbox:: -- --ignored --nocapture --test-threads=1
    if ($LASTEXITCODE) { throw "Toolbox: $root" }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    foreach ($pair in @(@('pack.zip','folder/test.png'),@('multi.zip','Zażółć kopia.png'))) {
        $zip=[IO.Compression.ZipFile]::OpenRead((Join-Path $root $pair[0]))
        try {
            if (!$zip.GetEntry($pair[1]) -or $zip.GetEntry($pair[1]).Length -ne (Get-Item "$root\test.png").Length) { throw 'ZIP' }
        } finally { $zip.Dispose() }
    }
    'ZIP OK'
    .\tools\test_workspace.ps1 -Clean $root
} finally {
    $env:EXPLORER_TEST_ROOT = $previous
    Pop-Location
}
