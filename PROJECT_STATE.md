# Stan projektu

Ostatnia aktualizacja: 2026-12-23

## Bieżący stan

- Cel użytkownika to prosty, osobisty eksplorator plików w Rust dla Windows 10 x64.
- Wersja 0.3.0 w Rust i windows-rs, z własną listą plików zamiast widoku Windows. Uruchom `Pliki.exe` z katalogu projektu. Budowanie i testy opisują `TECH_STACK.md` oraz `docs/prototyp.md`.
- Projekt jest w Gicie na gałęzi `main`, bez zdalnego repozytorium. Tagi: `v0.1.2` przed zmianą wyglądu, `v0.2.0` nowy wygląd na liście Windows, `v0.3.0` własna lista.

## Ostatni rezultat

- Priorytet użytkownika to skrajna szybkość na jego komputerze. Zasada: wątek okna nie pyta dysku ani powłoki Windows, robią to wątki w tle.
- Czas od otwarcia do ostatniej zmiany obrazu (test `visible`): folder użytkownika z 47 plikami PNG 35/30/33 ms, w 0.2.0 było 790/769/743. System32, 4644 pozycje: 42/36/31 ms.
- `check.ps1` bez ostrzeżeń, testy okna `navigation` i `operations` przeszły w release.

## Otwarte sprawy i następny krok

- Użytkownik sam testuje interfejs. Bez ręcznych testów przez Computer Use. Zebrać uwagi do nowej listy, zwłaszcza przeciągania fizyczną myszą i menu, w tym 7-Zip.
- Braki wobec listy Windows: znaczniki stanu OneDrive i Dropbox, wchodzenie do ZIP jak do folderu, telefony po kablu, lista udziałów `\\serwer`. Ctrl+Z cofa tylko ostatnią zmianę nazwy.
- Nie sprawdzono skalowania ekranu innego niż 100% ani dysków sieciowych i USB.
- Gałąź `szkic/petrol` zawiera niedziałający szkic odrzuconego wariantu „Teczka”.
