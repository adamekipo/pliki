# Stan projektu

Ostatnia aktualizacja: 2026-12-23

## Bieżący stan

- Cel użytkownika to prosty, osobisty eksplorator plików w Rust dla Windows 10 x64.
- Wersja 0.4.0 w Rust i windows-rs, z własną listą plików zamiast widoku Windows. Uruchom `Pliki.exe` z katalogu projektu. Budowanie i testy opisują `TECH_STACK.md` oraz `docs/prototyp.md`.
- Projekt jest w Gicie na gałęzi `main`, bez zdalnego repozytorium. Tagi: `v0.1.2` przed zmianą wyglądu, `v0.2.0` nowy wygląd na liście Windows, `v0.3.0` własna lista, `v0.4.0` cofanie operacji.

## Ostatni rezultat

- Ctrl+Z cofa kolejno do 50 operacji: kopiowanie, przenoszenie, usuwanie do Kosza, zmianę nazwy, nowy folder i przeciąganie. Historia działa do zamknięcia programu. Cofnięte kopie trafiają do Kosza. Przywracanie nie nadpisuje istniejących plików.
- Operacje na plikach działają w tle. Zamknięcie okna czeka na ich koniec.
- Priorytet użytkownika to skrajna szybkość na jego komputerze. Zasada: wątek okna nie pyta dysku ani powłoki Windows, robią to wątki w tle. Jego folder z 47 plikami PNG otwiera się w ok. 35 ms.
- `check.ps1` bez ostrzeżeń, testy okna `navigation` i `operations` przeszły w release.

## Otwarte sprawy i następny krok

- Możliwe przyspieszenie: kopiowanie wielu małych plików. 1000 plików po 1 B mechanizm Windows (IFileOperation) kopiuje w 5,2–5,4 s, CopyFile w 4 wątkach w 0,3 s. Wymaga własnego postępu i obsługi konfliktów nazw.
- Użytkownik sam testuje interfejs. Bez ręcznych testów przez Computer Use. Zebrać uwagi, zwłaszcza do przeciągania fizyczną myszą i menu, w tym 7-Zip.
- Użytkownik nie potrzebuje: telefonów po kablu, wchodzenia do ZIP jak do folderu, znaczników OneDrive i Dropbox.
- Ctrl+Z nie cofa trwałego usunięcia, zastąpienia plików nową wersją, wklejania załączników (np. z poczty) ani operacji wykonanych w innych programach.
- Nie sprawdzono skalowania ekranu innego niż 100% ani dysków sieciowych i USB.
- Gałąź `szkic/petrol` zawiera niedziałający szkic odrzuconego wariantu „Teczka”.
