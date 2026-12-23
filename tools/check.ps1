$ErrorActionPreference = 'Stop'
Push-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
try {
    if (-not (Test-Path -LiteralPath 'Cargo.toml' -PathType Leaf)) {
        throw 'Brak Cargo.toml w katalogu projektu. Kontrola wymaga projektu Rust.'
    }
    $cargo = Get-Command cargo -CommandType Application -ErrorAction SilentlyContinue
    if (-not $cargo) { throw 'Nie znaleziono cargo w PATH.' }

    & $cargo.Source fmt --all --check
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    & $cargo.Source clippy --workspace --all-targets
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    & $cargo.Source test --workspace
    exit $LASTEXITCODE
} finally {
    Pop-Location
}
