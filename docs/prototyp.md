# Pierwszy prototyp eksploratora

Uruchom `Pliki.exe`. Kliknij dysk po lewej i dwukrotnie kliknij folder na liście. Wróć przyciskiem ↑, przez Alt+↑ lub Backspace. Tab przechodzi po kolejnych kolumnach i drzewie, Shift+Tab wraca. F6 przenosi do drzewa, w którym działają strzałki i Enter. Kliknięcie folderu w adresie otwiera go, a środkowy przycisk otwiera go w karcie w tle. Gdy ścieżka się nie mieści, „…” zastępuje początek i otwiera najbliższy ukryty folder. Kliknięcie obok, Ctrl+L, Alt+D albo F4 pokazuje pole z zaznaczoną ścieżką, a Ctrl+Backspace kasuje w nim słowo. W adres można wkleić ścieżkę pliku, wtedy otwiera się jego folder, albo nazwę zmiennej, np. `%APPDATA%`. Ctrl+N otwiera ten sam folder w nowym oknie, a Ctrl+Enter zaznaczony folder w nowej karcie. Możesz ją skopiować lub wpisać inną i zatwierdzić Enterem.

Drzewo po lewej rozwija ścieżkę od dysku do aktualnego folderu, zaznacza go i wczytuje jego podfoldery w tle. Kliknięcie strzałki przy folderze rozwija gałąź bez zmiany katalogu. F5 na liście odświeża widok i drzewo, np. po zmianach w innym programie. Po przewinięciu w głąb foldery nadrzędne zostają na górze drzewa, a kliknięcie otwiera wybrany z nich.

Uruchomienie bez wskazanego folderu, np. przez Win+E, otwiera folder ostatnio zamkniętego okna, a gdy go nie ma, „Ostatnie”.

Gwiazdka w polu adresu dodaje bieżący folder do „Ulubionych”, a wypełniona usuwa go z listy. W polu adresu są po kolei: kopiowanie ścieżki (na chwilę pokazuje ptaszek), filtr i gwiazdka. Osobna grupa przed „Nowym folderem” ma lupę, ikonę robota i ikonę konsoli, która otwiera PowerShell w bieżącym folderze. Ikona robota otwiera bieżący folder w programie z AI: Claude (tryb Work), Codex, Antigravity lub Antigravity IDE. Menu pokazuje tylko zainstalowane, a jedyny otwiera się od razu. Lista jest rysowana przez program i działa też ze strzałkami, Enterem i Escape. Test: `agents::window`. Co wykryto na komputerze, wypisuje `cargo test installed_agents -- --ignored --nocapture`. Po najechaniu na przycisk pojawia się jego opis. Zwykłe skróty systemowe są w sekcji „Foldery”.

„Ostatnie” pokazują do 50 różnych plików i folderów, od najnowszego. Dwuklik lub Enter otwiera pozycję, F5 odświeża listę. Aplikacja łączy historię odwiedzonych folderów i plików otwartych z tej listy z dostępnymi skrótami z katalogu Recent systemu Windows. Uwzględnia późniejsze modyfikacje znanych plików. Programy, które nie zgłaszają plików Windows, mogą nie trafić do historii. Dane aplikacji są w `%LOCALAPPDATA%\ExplorerRust\favorites.json` oraz `visits.json`.

Ctrl+P albo lupa obok nazwy programu otwiera skok do folderu. Wpisz fragment nazwy, wybierz strzałkami i naciśnij Enter. Kilka fragmentów zawęża wynik także po folderach nadrzędnych, np. `klient materiały`. Foldery używane częściej są wyżej. Program pomija foldery systemowe, ukryte, sieciowe i narzędziowe, np. `node_modules`.

Pozycję z „Ostatnich” ukryjesz z menu pod prawym przyciskiem. Plik zostaje na dysku. Prawy przycisk na pustym miejscu przywraca ukryte.

Widok „Szczegóły” pokazuje kolumnę „Długość” w folderach z nagraniami. Dostępność czasu trwania zależy od obsługi formatu przez Windows. Rozmiar ikon zmienia Ctrl z kółkiem myszy: od szczegółów do 256 punktów. Skróty są jak w Windows: Ctrl+Shift+1 bardzo duże, 2 duże, 3 średnie, 4 małe, 6 szczegóły. Program pamięta rozmiar ikon i sortowanie każdego folderu, także po ponownym uruchomieniu (`looks.json`). Podfoldery przejmują rozmiar ikon po folderze nadrzędnym, dopóki nie dostaną własnego. „Wstecz” i „Dalej” wracają do tego samego miejsca na liście i zaznaczenia.

Ctrl+F, Ctrl+E, F3 albo ikona lejka zawęża otwarty folder do nazw zawierających wpisane fragmenty, np. `faktura` albo `.mov`. Wielkość liter i polskie znaki nie mają znaczenia. Enter przechodzi do listy, Escape pokazuje znowu wszystko.

Okno przesuniesz za pasek z nazwą folderu. Podwójne kliknięcie tego paska maksymalizuje okno. Program pamięta położenie, rozmiar i maksymalizację okna oraz szerokość drzewa, którą zmienia się, przeciągając jego prawą krawędź (`window.json`). Szerokości kolumn listy poza nazwą też zostają (`columns.json`). Po powrocie z innego programu klawiatura jest tam, gdzie była. Prawy przycisk myszy w drzewie otwiera menu: nowa karta, ulubione, ścieżka i właściwości. Podwójne kliknięcie krawędzi drzewa albo kolumny przywraca zwykły podział. Enter na kilku elementach otwiera pliki, a foldery w kartach w tle; powyżej 15 elementów program pyta.

Ctrl+T albo plus obok tytułu otwiera nową kartę. Środkowy przycisk myszy na folderze, także w drzewie, otwiera go w karcie w tle, a na karcie ją zamyka. Ctrl+Tab i Ctrl+1–9 przełączają karty, Ctrl+W zamyka, Ctrl+Shift+T przywraca zamkniętą, a przeciąganie zmienia ich kolejność. Każda karta pamięta swoją historię, zaznaczenie i miejsce na liście. Po uruchomieniu bez wskazanego folderu wracają karty z ostatnio zamkniętego okna. Okno otwarte przez inny program na jednym folderze nie zastępuje zapisanych kart.

Karty można pokazać obok siebie: jedna, dwie lub trzy kolumny albo cztery kafle. Służą do tego przyciski obok widoku listy i Ctrl+Alt+1–4, a w oknie węższym niż 1000 px jeden przycisk z menu. Kliknięcie wybiera panel: dostaje niebieską ramkę, a adres, drzewo, filtr i skróty dotyczą jego folderu. Kliknięcie karty widocznej w innym panelu przechodzi do niego, każda inna karta otwiera się w aktywnym. Granice paneli przesuwa się myszą. Pliki można przeciągać między panelami. Gdy brakuje kart, nowy panel pokazuje ten sam folder. Zamknięcie karty oddaje panel następnej ukrytej karcie, a gdy takiej nie ma, panel znika. W węższych panelach lista pomija mniej ważne kolumny. Gdy trzy kolumny się nie mieszczą, widać dwie, zawsze razem z aktywną. Układ wraca po uruchomieniu. Sprawdza to test `panes`.

## Menu pod prawym przyciskiem

W zwykłym folderze kliknij prawym przyciskiem na liście plików. Menu dla zaznaczenia zawiera m.in. otwieranie, zmianę nazwy, kopiowanie, wycinanie, właściwości i dwa tryby usuwania. Dla pojedynczego pliku możesz wybrać program. Przy wykrytym 7-Zip dostępne są otwarcie w 7-Zip i dodanie do archiwum. Kliknięcie tła otwiera menu tworzenia folderu, wklejania, kopiowania ścieżki i właściwości. Shift + prawy przycisk otwiera menu Windows. „Ostatnie” i „Ten komputer” mają krótsze menu.

Ctrl+Shift+C kopiuje ścieżki wszystkich zaznaczonych plików, każdą w osobnej linii. Bez zaznaczenia kopiuje ścieżkę folderu.

Przeciągane pliki przyjmują foldery na liście, karty i drzewo. Na tym samym dysku pliki są przenoszone, na inny dysk kopiowane, Ctrl wymusza kopiowanie, a Shift przenoszenie. Przytrzymanie plików nad kartą przez 0,6 s otwiera jej folder. Ikona nowego folderu obok pola adresu działa jak Ctrl+Shift+N. Sprawdza to test `dragging`.

Po usunięciu pliku klawiatura zostaje przy następnym, a po wklejeniu zaznaczone są wszystkie wklejone pliki (do 300). Skróty na liście: Ctrl+C, Ctrl+X, Ctrl+V, Ctrl+A, Ctrl+Shift+N (nowy folder), F2 (zmiana nazwy), Delete, Shift+Delete, Alt+Enter (właściwości). Ctrl+Z cofa kolejno kopiowanie, przenoszenie, usuwanie do Kosza, zmianę nazwy, tworzenie folderu i przeciąganie. To samo jest w menu tła jako „Cofnij…”. Cofnięte kopie trafiają do Kosza.

Spacja pokazuje zaznaczony plik w dużym oknie bez uruchamiania programu: obraz (także SVG), film, dźwięk, PDF, Markdown albo tekst. SVG ma również miniatury na liście ikon. Strzałki przechodzą do następnego takiego pliku, Page Down do następnej strony PDF, a spacja lub Escape zamyka podgląd. Inne rodzaje plików nie mają podglądu. Kliknięcie filmu zatrzymuje go i wznawia. Program odtwarza tylko formaty obsługiwane przez Windows. PDF rysuje silnik wbudowany w Windows, bez Acrobata. Sąsiednie pliki i następna strona wczytują się z wyprzedzeniem.

Operacje na plikach są rzeczywiste. „Usuń na stałe” prosi o potwierdzenie i pomija Kosz. Shift+Delete również pomija Kosz.

„Policz rozmiary folderów” (Ctrl+Shift+S) liczy zaznaczone foldery, a bez zaznaczenia wszystkie i układa je od największego. Wynik zostaje do F5 albo zamknięcia programu. Znak „>” oznacza, że części folderu nie dało się odczytać.

## Nawigacja

Na Windows 10 x64 wybieram dysk z listy wykrytych dysków, otwieram folder i wracam do katalogu nadrzędnego. Po powrocie poprzednio otwarty folder jest zaznaczony. Sprawdź ten przebieg myszą i klawiaturą.

## Dane do prób operacji plikowych

W PowerShellu, z katalogu projektu, wykonaj `$katalog = .\tools\test_workspace.ps1`. Zmienna zawiera pełną ścieżkę nowego katalogu w systemowym folderze tymczasowym.

- Otwórz `Pusty folder`, wróć poziom wyżej i sprawdź zaznaczenie.
- Odszukaj `Zażółć plik.txt` i sprawdź wyświetlanie całej nazwy.
- Gdy pojawi się kopiowanie, skopiuj `Zrodlo\kopia.txt` do `Cel`. Pliki mają różną treść. Po anulowaniu kolizji plik źródłowy powinien zawierać `A`, a docelowy `B`.

Po próbie wykonaj `.\tools\test_workspace.ps1 -Clean $katalog`.

## Próba dużego folderu

1. Utwórz zestaw poleceniem `$katalog = .\tools\test_workspace.ps1 -Large`. Podfolder `5000 plikow` zawiera 5000 pustych plików o powtarzalnych nazwach.
2. Na komputerze docelowym otwórz ten folder. Zmierz czas od polecenia otwarcia do wyświetlenia pierwszych nazw. Wykonaj trzy otwarcia w tej samej wersji aplikacji i zapisz osobno pierwszy oraz kolejne wyniki.
3. W oddzielnej próbie wróć poziom wyżej od razu po otwarciu dużego folderu i wejdź do `Pusty folder`. Sprawdź, czy możesz nawigować podczas wczytywania i czy spóźnione wyniki nie zastępują zawartości aktualnego folderu.
4. Zapisz wersję aplikacji, tryb kompilacji, czasy i wynik próby nawigacji w podsumowaniu sesji. Posprzątaj poleceniem `.\tools\test_workspace.ps1 -Clean $katalog`.

## Zrzut okna

`.\tools\screenshot.ps1 -Folder C:\Windows -Output zrzut.png` uruchamia wersję release, zapisuje obraz jej okna i zamyka ją. Nie rusza myszy ani zapisanej historii. `-Recent` pokazuje „Ostatnie”, `-Width` i `-Height` zmieniają rozmiar, `-Click 106` wciska przycisk o podanym identyfikatorze z `src/main.rs`.

## Automatyczne próby okna

Testy są w `src/smoke.rs`. Skrypt tworzy dane, uruchamia podane testy równolegle i sprząta.

```powershell
.\tools\rust-env.ps1
.\tools\window_tests.ps1 -Tests navigation,operations
.\tools\window_tests.ps1 -Tests visible -Dirs 'C:\Windows\System32|E:\'
```

- `navigation` sprawdza przyciski, klawisze, drzewo, historię i zmiany z innego programu.
- `operations` sprawdza kopiowanie, przenoszenie, usuwanie, zmianę nazwy i ich cofanie, także na innym dysku. Skrypt usuwa potem z Kosza pliki testu. Działa w osobnej stacji okien, więc nie rusza schowka użytkownika.
- `copying` sprawdza własne kopiowanie: zawartość, atrybuty, długie ścieżki, zajęte nazwy i zablokowane pliki.
- `moving` sprawdza przenoszenie na tym samym i innym dysku, cofanie, trwałe usuwanie, łącza i zablokowane pliki. Na czas testu tworzy folder `pliki-test-*` w `%LOCALAPPDATA%`.
- `recents` sprawdza stronę Ostatnie: grupy, mysz, klawisze, przewijanie, zwijanie, ramkę i powrót do zwykłej listy.
- `sticky` sprawdza przyklejone foldery nadrzędne w drzewie i start w ostatnio zamkniętym folderze.
- `changes::many` sprawdza schowek i początek przeciągania 5000 plików oraz to, że Windows wkleja nasze pliki i skróty do nich. Działa w osobnej stacji okien.
- `changes::fresh` sprawdza zmiany z innego programu: czas pokazania, zachowanie zaznaczenia, zmianę nazwy folderu wyżej i ciągłe zmiany.
- `changes::tree` sprawdza, czy drzewo widzi cudze zmiany i nie zwija gałęzi, a `changes::odd_names` foldery z kropką lub spacją na końcu nazwy.
- `changes::showing` mierzy 60 otwarć podglądu.
- `installing` sprawdza instalację, aktualizację, skojarzenia i odinstalowanie w katalogu testowym i na podstawionym kluczu rejestru. Nie zmienia ustawień użytkownika.
- `visible`, `speed` i `thumbnails` to pomiary. Uruchamiaj je pojedynczo, bo równoległe zakłócają wyniki. `visible` podaje, po ilu milisekundach zmieniał się obraz okna.

## Narzędzia w 0.15.0

Lupa lub Ctrl+Shift+F otwiera wyszukiwanie po nazwie. „Największe pliki” w lewym panelu zaczynają od aktualnego katalogu. Zmień zakres na wybrany folder, dysk lub dyski lokalne. Okna w Rust współdzielą indeks danego zakresu, który powstaje w tle przy pierwszym użyciu. Dla dysków lokalnych ostatnią listę ścieżek i rozmiarów zapisujemy w file-index-v1.txt w katalogu ustawień. Podczas skanowania może ona zawierać stare wyniki. Na dyskach obsługiwanych przez watch.rs program aktualizuje zmienione katalogi. Wyniki obejmują maksymalnie 500 pozycji, a „Odśwież” skanuje ponownie. Dwuklik pokazuje folder. Małe miniatury pokazują wymiary po najechaniu. Duże miniatury pokazują dostępne wymiary, czas filmu i przy większych ikonach rozmiar pliku.

Przeciągnij pliki na „Półkę” po lewej lub wybierz „Dodaj do półki”. Kliknij półkę, aby przeciągnąć pliki dalej albo spakować zaznaczenie do ZIP. Bez zaznaczenia ZIP obejmie całą półkę. Usuwanie z półki usuwa tylko wpis. Od 0.14.1 półka pakuje przez 7-Zip. Przycisk pojawia się po wykryciu 7z.exe. W menu prawego przycisku do pakowania służy wyłącznie 7-Zip → Dodaj do archiwum… Powtarzające się nazwy w archiwum zatrzymują operację.

W zwykłym folderze F2 na grupie otwiera podgląd zmiany nazw. Usuwanie polskich znaków zachowuje wielkość liter, a opcja SEO dodatkowo zamienia spacje na łączniki i używa małych liter. Ctrl+V zapisuje obraz ze schowka jako PNG i włącza edycję nazwy. Kopie multimediów powstają obok oryginałów. Menu oferuje JPG, PNG, WebP i AVIF dla obrazów rastrowych oraz PNG dla SVG. Limit rozmiaru daje WebP lub MP4. Przyciski z gotowymi limitami ustawiają liczbę i jednostkę. Jeśli kodowanie nie osiągnie limitu, program zgłasza błąd. Operacje narzędzi nie wchodzą do historii Ctrl+Z. Przy błędzie w serii wcześniejsze wyniki pozostają na dysku.
