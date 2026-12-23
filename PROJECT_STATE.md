# Stan projektu

Ostatnia aktualizacja: 2026-12-23

## Bieżący stan

- Cel użytkownika to prosty, osobisty eksplorator plików w Rust dla Windows 10 x64.
- Wersja 0.2.0 w Rust i windows-rs. Uruchom `Pliki.exe` z katalogu projektu. Budowanie i testy opisują `TECH_STACK.md` oraz `docs/prototyp.md`.
- Projekt jest w Gicie na gałęzi `main`, bez zdalnego repozytorium. Tag `v0.1.2` to stan sprzed zmiany wyglądu, `v0.2.0` to nowy wygląd.

## Ostatni rezultat

- Użytkownik wybrał wariant wyglądu „Szron” spośród czterech makiet: chłodne jasne tło, lista plików jako biała karta, kobaltowy akcent. Własny pasek tytułu z nazwą folderu, pole adresu z kopiowaniem i gwiazdką, ikony z opisami po najechaniu, ikona aplikacji. Tekst drzewa nadal 13 px.
- `check.ps1` bez ostrzeżeń, test okna release przeszedł. Obejmuje teraz też przeciąganie, maksymalizację i najechanie na przycisk. Dla 5000 plików pierwsza nazwa była dostępna po 195, 165 i 165 ms.

## Otwarte sprawy i następny krok

- Użytkownik sam testuje interfejs. Bez ręcznych testów przez Computer Use. Zebrać uwagi do wyglądu, menu i jego komend, w tym 7-Zip.
- Nie sprawdzono skalowania ekranu innego niż 100%. Wysokości wierszy listy plików nie da się zmienić przez IVisualProperties (E_NOTIMPL).
- Gałąź `szkic/petrol` zawiera niedziałający szkic odrzuconego wariantu „Teczka”.
