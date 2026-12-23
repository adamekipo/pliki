# Buduje program, sprawdza go Defenderem i zapisuje instalator w Wydania.
# Numer wersji pochodzi z Cargo.toml. Plik „x64” działa na każdym procesorze
# 64-bitowym i jest do udostępniania, drugi jest dostrojony do tego komputera.
Push-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
try {
    cargo build --release --locked
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    $exe = Get-Item 'target\release\explorer-rust.exe'
    $version = $exe.VersionInfo.ProductVersion
    $null = New-Item -ItemType Directory -Force 'Wydania'
    $setup = Join-Path $PWD "Wydania\Pliki-instalator-$version.exe"
    Copy-Item $exe.FullName $setup

    # Ta zmienna ma pierwszeństwo przed ustawieniem z .cargo\config.toml.
    $env:RUSTFLAGS = '-C target-cpu=x86-64'
    cargo build --release --locked --target-dir target\x64
    $code = $LASTEXITCODE
    Remove-Item Env:RUSTFLAGS
    if ($code) { exit $code }
    $public = Join-Path $PWD "Wydania\Pliki-instalator-x64.exe"
    Copy-Item 'target\x64\release\explorer-rust.exe' $public

    $scanner = Get-ChildItem "$env:ProgramData\Microsoft\Windows Defender\Platform\*\MpCmdRun.exe" -ErrorAction SilentlyContinue |
        Sort-Object { ($_.Directory.Name -replace '-.*') -as [version] } | Select-Object -Last 1 -ExpandProperty FullName
    if (-not $scanner) { $scanner = "$env:ProgramFiles\Windows Defender\MpCmdRun.exe" }
    foreach ($file in $setup, $public) {
        & $scanner -Scan -ScanType 3 -File $file -DisableRemediation
        $clean = $LASTEXITCODE -eq 0
        if (-not $clean) { Write-Warning "Defender nie potwierdził, że plik jest czysty (kod $LASTEXITCODE). Nie wydawaj tej wersji."; exit 1 }
        "Instalator: $file"
        "SHA-256: $((Get-FileHash $file).Hash)"
    }
} finally { Pop-Location }
