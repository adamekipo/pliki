# Uruchom w biezacej sesji PowerShell przed cargo lub check.ps1.
$localTools = Join-Path (Split-Path -Parent $PSScriptRoot) '.tools'
if (Test-Path -LiteralPath "$localTools\cargo\bin\cargo.exe") {
    $env:CARGO_HOME = "$localTools\cargo"
    $env:RUSTUP_HOME = "$localTools\rustup"
    $env:Path = "$env:CARGO_HOME\bin;$env:Path"
}
