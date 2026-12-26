# Aktualizuje zainstalowane Pliki najnowszym instalatorem z Wydania i sprawdza wynik.
# Uruchamiać w zwykłym terminalu użytkownika.
$ErrorActionPreference = 'Stop'
$version = ([regex]'(?m)^version = "(.+?)"').Match((Get-Content -Raw "$PSScriptRoot\..\Cargo.toml")).Groups[1].Value
$setup = (Resolve-Path "$PSScriptRoot\..\Wydania\Pliki-instalator-$version.exe").Path
$run = Start-Process $setup -ArgumentList '--update' -Wait -PassThru -WindowStyle Hidden
$entry = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Pliki'
$exe = Join-Path $entry.InstallLocation 'Pliki.exe'
"kod wyjścia: $($run.ExitCode)"
"wersja: $($entry.DisplayVersion)"
"plik zgodny z instalatorem: $((Get-FileHash $exe).Hash -eq (Get-FileHash $setup).Hash)"
"foldery otwiera: $((Get-Item 'HKCU:\Software\Classes\Directory\shell\open\command').GetValue(''))"
"Win+E otwiera: $((Get-Item 'HKCU:\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command').GetValue(''))"
