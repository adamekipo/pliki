# Stan projektu

Ostatnia aktualizacja: 2026-12-24

## Bieżący stan

- Cel użytkownika to prosty, osobisty eksplorator plików w Rust dla Windows 10 x64.
- Wersja 0.12.0 w Rust i windows-rs, z własną listą plików zamiast widoku Windows. Uruchom `Pliki.exe` z katalogu projektu. Budowanie i testy opisują `TECH_STACK.md` oraz `docs/prototyp.md`.
- Projekt jest w Gicie na gałęzi `main` i w publicznym repozytorium https://github.com/adamekipo/pliki (prośba użytkownika z 2026-12-23). Nie wysyłać tam nazw klientów, prywatnych ścieżek ani zrzutów z prawdziwymi folderami. Tagi: `v0.1.2` przed zmianą wyglądu, `v0.2.0` nowy wygląd na liście Windows, `v0.3.0` własna lista, `v0.4.0` cofanie operacji, `v0.5.0` szybkie kopiowanie i instalator, `v0.6.0` szybkie przenoszenie i trwałe usuwanie, `v0.7.0` Ostatnie jak w Windows, `v0.8.0` przyklejone foldery w drzewie, ramka, PowerShell i powrót do zamkniętego okna, `v0.9.0` karty, podgląd, skok do folderu, filtr, rozmiary folderów, `v0.10.0` własne ikony, drzewo, ramka i zmiana nazwy bez kontrolek Windows.

## Ostatni rezultat

- Wersja 0.10.0 usuwa rysowanie przez Windows (polecenie użytkownika z 2026-12-23): ikony typów, drzewo, nagłówek kolumn, ramka zaznaczania i pole zmiany nazwy są własne. Programy zachowują obrazek ze swojego pliku. Windows rysuje jeszcze paski przewijania, tekst w polach adresu, filtra i skoku, menu prawego przycisku i dymki.
- 0.10.1 naprawia podgląd filmów (2026-12-24): pierwsza klatka mieści się w swoim polu, przejście z filmu do następnego pliku trwa ok. 10 ms zamiast 300 (odtwarzacz kończy pracę w tle, a czekają na niego tylko klawisze pracujące na plikach), a strzałki w lewo i w prawo przechodzą między plikami także na końcu rzędu ikon. Pilnuje tego test `preview::films`.
- 0.10.2 naprawia miniatury PNG (2026-12-24): Windows oddaje je z kolorem nieprzemnożonym przez przezroczystość i czasem w rozmiarze zapisanym dla mniejszych ikon. `src/work.rs` przemnaża kolory, a za małą kopię zastępuje własnym odczytem. Pilnuje tego test `thumbnails_from_windows`.
- Pomiary 0.10.0 wobec Eksploratora na `E:\Temp\Test` (mediany 3–5 prób, Eksplorator → Pliki): skopiowanie 5000 dokumentów (205 MB) 34,1 → 1,96 s, przeniesienie 51,5 → 3,4 s, otwarcie 5000 plików 399 → 52 ms, 9000 folderów 317 → 53 ms, ekran zdjęć 12 Mpix 2284 → 467 ms, nowe okno w folderze z 5000 plików 1403 → 287 ms (0.9.0: 1621). Starsze 58 s dla kopiowania pochodzi z wirtualnego dysku P: i nie nadaje się do publikacji.
- Kopiowanie jest przy granicy możliwości: 6, 8 i 12 wątków oraz własny odczyt z zapisem nie są szybsze od obecnych 4 wątków z CopyFileExW.
- Kolejność startu jest celowa: lista, reszta okna, potem fokus i rejestracja przeciągania (`STARTED` w `src/main.rs`), bo te dwa kroki zajmują Windows ok. 50 ms. `theme::at_once` wyłącza animację pojawiania się okna, która trwała ok. 250 ms.
- Wersja 0.11.0 (2026-12-24, zainstalowana i opublikowana na GitHubie): przeciąganie na karty i drzewo oraz między oknami zawsze przez własny silnik (wcześniej między oknami kopiował Windows) i przycisk „Nowy folder” obok pola adresu. Test: `dragging`. Film w README pokazuje okno bez tego przycisku.
- Wersja 0.12.0 (2026-12-24, prośby użytkownika, zainstalowana i opublikowana na GitHubie): przycisk nowego folderu to sama ikona, a karty można pokazać w 2 lub 3 kolumnach albo w 4 kaflach (`src/panes.rs`, test `panes`). `Pliki.exe` w katalogu projektu już to ma. Podział okna trwa ok. 20 ms, krok przesuwania granicy z malowaniem czterech list 14–18 ms, start bez zmian wobec 0.11.0. Pułapka: malowanie listy wolno wyłączać (`List::stand`) dopiero, gdy jest widoczna, inaczej traci nagłówek i dostaje zbędne paski przewijania.
- Wersja 0.9.0 dodała funkcje w osobnych commitach, żeby dało się je wycofać przez `git revert`: karty, podgląd (dwa commity, najpierw cofa się nowszy), skok do folderu, rozmiary folderów, filtr, Claude Code, kopiowanie wielu ścieżek i ukrywanie z Ostatnich. Próba wycofania: bez konfliktu poza filtrem i ukrywaniem, gdzie zostają 1–2 drobne miejsca do ręcznego poprawienia.
- Podgląd pod spacją obejmuje tylko obrazy, film, dźwięk, PDF, Markdown i pliki tekstowe (decyzja użytkownika). PDF rysuje silnik Windows: 400 stron w 0,34 s, potem 0,11 s, następna strona 5 ms. Własny silnik PDF uznano za zbędny.
- `tools\release.ps1` tworzy dwa instalatory: `Pliki-instalator-<wersja>.exe` dostrojony do komputera użytkownika i `Pliki-instalator-x64.exe` do udostępniania. Ten drugi trafia do Releases na GitHubie, link w README prowadzi do najnowszego.
- Drzewo trzyma u góry foldery nadrzędne przewiniętego miejsca (`src/sidebar/tree.rs`), najwyżej 8 i do 2/5 wysokości. Klik otwiera folder. Bardzo głębokie gałęzie przesuwają się w lewo. Doczytywanie dużych folderów nie cofa już drzewa, gdy użytkownik je przewinął.
- Przycisk PowerShell w polu adresu otwiera konsolę w bieżącym folderze. Jest wyłączony w Ostatnich i Ten komputer.
- Start bez wskazanego folderu otwiera folder ostatnio zamkniętego okna (`last.json`), a gdy go nie ma, Ostatnie.
- Ostatnie wyglądają jak Szybki dostęp w Windows 10: kafelki „Często używane foldery” (najpierw ulubione, razem zwykle 12) i do 50 wierszy „Ostatnio używane pliki”. Grupy można zwijać. Układ jest stały, więc przyciski widoku są tu wyłączone. Zaznaczanie ramką zaczyna się w pustym miejscu albo obok nazwy pliku, Ctrl zachowuje wcześniejszy wybór.
- Częstość folderów liczy `history.json`: waga rośnie z każdym wejściem i maleje o połowę co tydzień, foldery mijane po drodze się nie liczą. Pierwsze uruchomienie przejmuje starą historię i listę częstych folderów z Windows.
- `tools\update.ps1` aktualizuje zainstalowany program bez pytań (instalator z opcją `--update`) i sprawdza wynik. Uruchamiać w terminalu użytkownika, bo zapisy do AppData z sesji agenta mogą być widoczne tylko dla aplikacji agenta.
- Ctrl+Z cofa kolejno do 50 operacji: kopiowanie, przenoszenie, usuwanie do Kosza, zmianę nazwy, nowy folder i przeciąganie. Historia działa do zamknięcia programu. Cofnięte kopie trafiają do Kosza. Przywracanie nie nadpisuje istniejących plików.
- Operacje na plikach działają w tle. Zamknięcie okna czeka na ich koniec.
- Kopiowanie, przenoszenie i trwałe usuwanie na dyskach lokalnych wykonuje sam program, każde w czasie poniżej 1 s dla 1000 małych plików (przez Windows 3–7 s). Zajęte nazwy, dowiązania, pliki z chmury, foldery systemowe, błędy oraz dyski sieciowe i wymienne przejmuje Windows ze swoimi pytaniami.
- Przenoszenie na inny dysk usuwa oryginał dopiero po skopiowaniu i tylko wtedy, gdy się w tym czasie nie zmienił.
- Zmiana ścieżek działa w jednym wątku. W czterech 1000 plików trwało ponad 5 s.
- Instalator to ten sam EXE pod nazwą `Wydania\Pliki-instalator-<wersja>.exe`, tworzy go `tools\release.ps1`. Instaluje w `%LOCALAPPDATA%\Programs\Pliki` bez uprawnień administratora. Uruchomienie nowszego instalatora aktualizuje program, także przy otwartych oknach.
- Opcja domyślnego eksploratora przejmuje foldery, dyski i Win+E w HKCU i przywraca poprzednie wartości po wyłączeniu lub odinstalowaniu.
- Priorytet użytkownika to skrajna szybkość na jego komputerze. Zasada: wątek okna nie pyta dysku ani powłoki Windows, robią to wątki w tle. Jego folder z 47 plikami PNG otwiera się w ok. 35 ms.
- `check.ps1` bez ostrzeżeń, testy okna `navigation`, `operations`, `copying`, `moving`, `recents`, `sticky`, `installing`, `hide`, `paths`, `filter`, `sizes`, `jump`, `preview::window` i `tabs` przeszły w release.

## Otwarte sprawy i następny krok

- Opis na GitHubie jest po angielsku (`README.md`) i po polsku (`README.pl.md`), z filmem, wykresem i zrzutami z wymyślonymi folderami. Film i liczby pochodzą z pomiarów 0.10.0, tło nagrań to `E:\Temp\Test`. Po zmianie wyglądu lub szybkości odświeżyć `docs/obrazy` i tabelę wyników. Historia z filmem została opublikowana na LinkedIn 2026-12-24 na polecenie użytkownika. Historia repozytorium jest od 2026-12-24 przepisana bez parametrów komputera; nie wysyłać starych klonów.
- Następny krok: zebrać uwagi użytkownika i czytelników, zwłaszcza zgłoszenia wolnych folderów.
- Własne drzewo nie jest widoczne dla czytników ekranu, wcześniej zapewniała to kontrolka Windows.
- Zmianę z innego programu lista pokazuje po ok. 0,6 s, bo tyle zbiera ją powłoka Windows.
- Na koncie użytkownika działa instalacja: 0.6.0 zainstalował sam i potwierdził Win+E, 0.7.0, 0.8.0, 0.9.0, 0.10.0–0.10.2, 0.11.0 i 0.12.0 wgrał agent przez `tools\update.ps1` (2026-12-24). Nie sprawdzono jeszcze otwierania folderów z innych programów ani pełnego odinstalowania z prawdziwego konta.
- Kosz zostaje bez zmian, użytkownik z niego nie korzysta (decyzja z 2026-12-23). Usuwanie do Kosza 1000 plików luzem trwa ok. 7 s.
- Plik nie ma podpisu cyfrowego. Skan Defenderem jest czysty, ale braku blokady w przyszłości nie da się zagwarantować bez certyfikatu do podpisywania kodu. Nie dodawać wyjątków w Defenderze.
- Windows Explorer zostaje dla ikony Explorera na pasku zadań, Kosza, Panelu sterowania, okien „Otwórz/Zapisz” i programów, które uruchamiają `explorer.exe` wprost.
- Użytkownik sam testuje interfejs. Bez ręcznych testów przez Computer Use. Zebrać uwagi, zwłaszcza do przeciągania fizyczną myszą i menu, w tym 7-Zip.
- Użytkownik nie potrzebuje: telefonów po kablu, wchodzenia do ZIP jak do folderu, znaczników OneDrive i Dropbox.
- Ctrl+Z nie cofa trwałego usunięcia, zastąpienia plików nową wersją, wklejania załączników (np. z poczty) ani operacji wykonanych w innych programach.
- Nie sprawdzono skalowania ekranu innego niż 100% ani dysków sieciowych i USB.
- Licencja repozytorium: MIT (decyzja użytkownika z 2026-12-23), plik `LICENSE`. Autor podpisany jako adamkowalski.pl.
- Nie sprawdzono na żywo startu Claude Code z przycisku ani wersji x64 na innym komputerze.
- Gałąź `szkic/petrol` (tylko lokalna) zawiera niedziałający szkic odrzuconego wariantu „Teczka”.
