# Indeks materiałów i źródeł projektu

Ten plik służy do szybkiego odnajdywania dokumentacji, wytycznych i materiałów wejściowych bez konieczności przeszukiwania całego repozytorium przez agenta.
Indeks opiera się na rolach i ścieżkach plików. Aktualizuj go, gdy do projektu dojdą nowe istotne dokumenty, makiety lub specyfikacje.

## Wymagania i specyfikacja (MVP / Scope)

- [Pierwszy prototyp](docs/prototyp.md) obejmuje scenariusz nawigacji, dane do prób operacji plikowych oraz pomiar otwierania dużego folderu.

## Architektura i API

- *Brak zaindeksowanych materiałów na starcie.*
- *(Przykłady wpisów w toku prac: `docs/api.yaml`, schematy bazy danych, opisy architektury)*

## UI / UX / Assety graficzne

- Wariant „Szron” wybrany przez użytkownika 2026-12-23. Paleta, czcionki i rysowanie są w `src/theme.rs`, układ okna w `App::areas` i `App::layout` w `src/main.rs`, wiersze i kafelki listy w `src/list.rs`.
- `assets/pliki.ico` to ikona aplikacji, tworzy ją `tools/make_icon.py`.
- *(Przykłady wpisów w toku prac: linki do makiet Figma, katalogi z grafikami `assets/`, zrzuty ekranów)*

## Zasada korzystania

1. Przed rozpoczęciem zadania agent sprawdza ten indeks, aby wytypować wyłącznie te materiały, które bezpośrednio dotyczą jego zadania.
2. Nie należy wczytywać wszystkich dokumentów na raz do kontekstu.
3. Gdy użytkownik doda nowe dokumenty lub pliki źródłowe, dodaj tu krótki wpis ze ścieżką i jednozdaniowym opisem przeznaczenia.
