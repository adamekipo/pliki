# Stan projektu

Ostatnia aktualizacja: 2026-12-23

## Bieżący stan

- Cel użytkownika to prosty, osobisty eksplorator plików w Rust dla Windows 10 x64.
- Prototyp 0.1.2 w Rust i windows-rs na Windows 10 x64. Uruchom `Pliki.exe` z katalogu projektu. Budowanie i testy opisują `TECH_STACK.md` oraz `docs/prototyp.md`.

## Ostatni rezultat

- Boczne przyciski myszy Wstecz i Dalej korzystają z historii folderów. Automatyczny test okna potwierdził oba kierunki i zaznaczenie po powrocie. Pliki.exe zaktualizowany, tekst drzewa nadal 13 px. Sesja zakończona, następny krok to ocena na fizycznej myszy użytkownika.

- Drzewo rozwija bieżącą ścieżkę i wczytuje podfoldery w tle. Przycisk ulubionych pokazuje samą gwiazdkę. W widoku folderu działa własne menu, Shift + prawy klik otwiera pełne menu Windows. Historia zawiera do 50 pozycji.
- Kontrola Rust i automatyczny test okna release przeszły. Zweryfikowano rozwijanie i zaznaczenie, obsługę komunikatów prawego przycisku na tle i pozycji listy oraz tworzenie folderów o różnych nazwach. Dla 5000 plików pierwsza nazwa w ostatniej serii była dostępna po 465, 329 i 305 ms.

## Otwarte sprawy i następny krok

- Użytkownik sam testuje interfejs. Bez ręcznych testów przez Computer Use. Zebrać uwagi o menu i jego komendach, w tym 7-Zip. Przy dalszej optymalizacji oddzielić koszt uzupełniania dużej gałęzi od czasu otwarcia folderu.
