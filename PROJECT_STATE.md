# Stan projektu

Ostatnia aktualizacja: 2026-12-23

## Bieżący stan

- Cel użytkownika to prosty, osobisty eksplorator plików w Rust dla Windows 10 x64.
- Wersja 0.5.0 w Rust i windows-rs, z własną listą plików zamiast widoku Windows. Uruchom `Pliki.exe` z katalogu projektu. Budowanie i testy opisują `TECH_STACK.md` oraz `docs/prototyp.md`.
- Projekt jest w Gicie na gałęzi `main`, bez zdalnego repozytorium. Tagi: `v0.1.2` przed zmianą wyglądu, `v0.2.0` nowy wygląd na liście Windows, `v0.3.0` własna lista, `v0.4.0` cofanie operacji, `v0.5.0` szybkie kopiowanie i instalator.

## Ostatni rezultat

- Ctrl+Z cofa kolejno do 50 operacji: kopiowanie, przenoszenie, usuwanie do Kosza, zmianę nazwy, nowy folder i przeciąganie. Historia działa do zamknięcia programu. Cofnięte kopie trafiają do Kosza. Przywracanie nie nadpisuje istniejących plików.
- Operacje na plikach działają w tle. Zamknięcie okna czeka na ich koniec.
- Kopiowanie na dyskach lokalnych wykonuje program w 4 wątkach (1000 małych plików w ok. 0,3 s zamiast 5–7 s). Zajęte nazwy, dowiązania, pliki z chmury, błędy oraz dyski sieciowe i wymienne przejmuje Windows ze swoimi pytaniami. Przenoszenie i usuwanie nadal wykonuje Windows.
- Instalator to ten sam EXE pod nazwą `Wydania\Pliki-instalator-<wersja>.exe`, tworzy go `tools\release.ps1`. Instaluje w `%LOCALAPPDATA%\Programs\Pliki` bez uprawnień administratora. Uruchomienie nowszego instalatora aktualizuje program, także przy otwartych oknach.
- Opcja domyślnego eksploratora przejmuje foldery, dyski i Win+E w HKCU i przywraca poprzednie wartości po wyłączeniu lub odinstalowaniu.
- Priorytet użytkownika to skrajna szybkość na jego komputerze. Zasada: wątek okna nie pyta dysku ani powłoki Windows, robią to wątki w tle. Jego folder z 47 plikami PNG otwiera się w ok. 35 ms.
- `check.ps1` bez ostrzeżeń, testy okna `navigation`, `operations`, `copying` i `installing` przeszły w release.

## Otwarte sprawy i następny krok

- Użytkownik ma zainstalować 0.5.0 i sprawdzić Win+E oraz otwieranie folderów z innych programów. Agent nie instalował programu na jego koncie. Nie sprawdzono pełnego odinstalowania z prawdziwego konta.
- Plik nie ma podpisu cyfrowego. Skan Defenderem jest czysty, ale braku blokady w przyszłości nie da się zagwarantować bez certyfikatu do podpisywania kodu. Nie dodawać wyjątków w Defenderze.
- Windows Explorer zostaje dla ikony Explorera na pasku zadań, Kosza, Panelu sterowania, okien „Otwórz/Zapisz” i programów, które uruchamiają `explorer.exe` wprost.
- Użytkownik sam testuje interfejs. Bez ręcznych testów przez Computer Use. Zebrać uwagi, zwłaszcza do przeciągania fizyczną myszą i menu, w tym 7-Zip.
- Użytkownik nie potrzebuje: telefonów po kablu, wchodzenia do ZIP jak do folderu, znaczników OneDrive i Dropbox.
- Ctrl+Z nie cofa trwałego usunięcia, zastąpienia plików nową wersją, wklejania załączników (np. z poczty) ani operacji wykonanych w innych programach.
- Nie sprawdzono skalowania ekranu innego niż 100% ani dysków sieciowych i USB.
- Gałąź `szkic/petrol` zawiera niedziałający szkic odrzuconego wariantu „Teczka”.
