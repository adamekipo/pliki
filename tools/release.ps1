# Buduje program, sprawdza go Defenderem i zapisuje instalator w Wydania.
# Numer wersji pochodzi z Cargo.toml.
Push-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
try {
    cargo build --release --locked
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    $exe = Get-Item 'target\release\explorer-rust.exe'
    $version = $exe.VersionInfo.ProductVersion
    $null = New-Item -ItemType Directory -Force 'Wydania'
    $setup = Join-Path $PWD "Wydania\Pliki-instalator-$version.exe"
    Copy-Item $exe.FullName $setup

    $scanner = Get-ChildItem "$env:ProgramData\Microsoft\Windows Defender\Platform\*\MpCmdRun.exe" -ErrorAction SilentlyContinue |
        Sort-Object { ($_.Directory.Name -replace '-.*') -as [version] } | Select-Object -Last 1 -ExpandProperty FullName
    if (-not $scanner) { $scanner = "$env:ProgramFiles\Windows Defender\MpCmdRun.exe" }
    & $scanner -Scan -ScanType 3 -File $setup -DisableRemediation
    $clean = $LASTEXITCODE -eq 0
    if (-not $clean) { Write-Warning "Defender nie potwierdził, że plik jest czysty (kod $LASTEXITCODE). Nie wydawaj tej wersji."; exit 1 }
    "Instalator: $setup"
    "SHA-256: $((Get-FileHash $setup).Hash)"
} finally { Pop-Location }
