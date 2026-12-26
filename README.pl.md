# Pliki

Szybki eksplorator plików dla Windows, napisany w Rust. Działa bez uprawnień administratora i bez łączenia się z internetem.

Aktualne wydanie: **0.15.0**. Dodaje szybką półkę plików, wyszukiwanie po nazwie, ranking największych plików, podgląd hurtowej zmiany nazw, konwersję obrazów i zapisywanie PNG ze schowka. Te funkcje działają w Ruście bez uruchamiania Tools.exe ani WinForms.

### [⬇ Pobierz instalator dla Windows (64-bit)](https://github.com/adamekipo/pliki/releases/latest/download/Pliki-instalator-x64.exe)

[English description](README.md)

![Pliki z kartami, klikalnymi folderami w adresie, drzewem i miniaturami](docs/obrazy/okno.png)

## Film, 90 sekund

Najpierw krótkie anime o czekaniu na kopiowanie, potem pomiar. Po jednym zmierzonym przebiegu każdego programu, obok siebie i w czasie rzeczywistym, nagranym w starszej wersji 0.10.0. Pliki kończą po 2 sekundach. Resztę czasu Eksploratora wypełniają ich funkcje. Film ma dźwięk i polskiego lektora.

https://github.com/user-attachments/assets/ef421dd5-d038-4d5d-b435-1b9c2d6be7f6

## Pomiary wobec Eksploratora Windows

Poniższa tabela porównuje Pliki 0.13.4 z Eksploratorem Windows na tym samym laptopie i tych samych folderach, 25 grudnia 2026. Aktualne wydanie to 0.15.0. Każdy czas to mediana z trzech do sześciu prób.

| Zadanie | Eksplorator Windows | Pliki |
|---|---|---|
| Skopiowanie folderu z 5000 dokumentów (205 MB) | 34 s | **2,2 s** |
| Przeniesienie 5000 plików do innego folderu | 50 s | **3,7 s** |
| Otwarcie folderu z 5000 plików | 0,37 s | **0,05 s** |
| Otwarcie folderu z 9000 folderów | 0,31 s | **0,05 s** |
| Wypełnienie ekranu miniaturami zdjęć 12 Mpix | 2,2 s | **0,45 s** |
| Nowe okno w folderze z 5000 plików | 1,4 s | **0,29 s** |

![Wykres słupkowy tych sześciu wyników](docs/obrazy/porownanie.pl.png)

To zrzuty ekranu z pomiarów. Każda kolumna pokazuje oba programy w tej samej chwili po wysłaniu polecenia.

![Otwarcie folderu ze zdjęciami: Pliki pokazują wszystkie miniatury po 0,5 s, Eksplorator Windows po 2,3 s](docs/obrazy/pomiar-zdjecia.pl.png)

![Otwarcie 5000 plików: Pliki pokazują listę po 0,06 s, Eksplorator Windows po 0,4 s](docs/obrazy/pomiar-folder.pl.png)

<details>
<summary>Jak robiliśmy testy</summary>

- **Warunki:** ten sam laptop z Windows 10, Microsoft Defender włączony dla obu programów.
- **Otwieranie i miniatury:** osobny program wysyłał polecenie, odczytywał ekran do 60 razy na sekundę i zapisywał, kiedy obraz przestał się zmieniać.
- **Kopiowanie i przenoszenie:** czas od Ctrl+V do chwili, gdy ostatni plik był w folderze docelowym. Bez nagrywania ekranu, bo nagrywanie spowalnia Eksplorator.
- **Kolejność:** programy działały na zmianę, żeby żaden nie miał zawsze rozgrzanej pamięci dysku.
- **Zdjęcia:** każda próba dostała nowy folder ze 120 zdjęciami, więc żadne miniatury nie były zapisane wcześniej.
- **Przenoszenie:** oba foldery leżały na tym samym dysku.

U Ciebie czasy będą inne. Zależą od dysku, liczby plików i programu antywirusowego.

</details>

## Co działa inaczej

| W Eksploratorze Windows 10 | W Plikach |
|---|---|
| Brak kart | Karty. Po ponownym uruchomieniu wracają na miejsce |
| Jeden folder w oknie | Do czterech: dwie lub trzy kolumny albo cztery kafle. Pliki można między nimi przeciągać |
| Do folderu prowadzi drzewo, przypięty skrót albo pełna ścieżka | Ctrl+P, kilka liter nazwy, Enter |
| Okienko podglądu zależy od zainstalowanych programów | Spacja pokazuje zdjęcia, filmy, PDF, Markdown i tekst w dużym oknie. Strzałki przechodzą do następnego pliku |
| Szukanie przegląda też wszystkie podfoldery | Ctrl+F zawęża otwarty folder w trakcie pisania |
| Foldery nadrzędne znikają z drzewa przy przewijaniu | Foldery nadrzędne zostają na górze drzewa, na jeden klik |
| Środkowy przycisk myszy na folderze otwiera nowe okno | Otwiera kartę w tle, także z drzewa i z paska adresu |
| Rozmiar folderu jest we Właściwościach, po jednym | Ctrl+Shift+S liczy wszystkie i układa od największego |
| Menu rośnie z każdym zainstalowanym programem | Krótkie menu z operacjami na plikach. Shift + prawy przycisk otwiera menu Windows |
| Konsola w folderze wymaga kilku kliknięć | Jeden przycisk otwiera PowerShell, drugi otwiera folder w Claude, Codex albo Antigravity |

![Ctrl+P znajduje foldery po kilku literach nazwy](docs/obrazy/szukanie.png)

### Na co dzień

- **Adres:** kliknij dowolny folder ścieżki, żeby do niego przejść. Kliknij obok albo naciśnij Ctrl+L, żeby wpisać adres. Działają też ścieżki plików i nazwy typu `%APPDATA%`.
- **Rozmiar ikon:** Ctrl z kółkiem myszy zmienia go od szczegółów do 256 px. Każdy folder pamięta swój rozmiar i sortowanie.
- **Układ:** krawędzie drzewa, paneli i kolumn można przeciągać. Pliki pamiętają szerokości oraz rozmiar i położenie okna.
- **Zmiana nazwy:** Tab zapisuje nazwę i przechodzi do następnego pliku.
- **Klawiatura:** Tab przechodzi po panelach i drzewie. Ctrl+Enter otwiera zaznaczone foldery w kartach.
- **Po operacji:** po usunięciu pliku klawiatura zostaje przy następnym. Wklejone pliki są zaznaczone.

Kopiowanie, wycinanie, wklejanie, przeciąganie, zmiana nazwy pod F2, cofanie pod Ctrl+Z, Kosz, ostatnie pliki i częste foldery działają tak, jak znasz to z Windows. Pliki możesz też upuścić na kartę albo na folder w drzewie.

![Cztery foldery w jednym oknie](docs/obrazy/panele.png)

![Wybór programu AI, w którym otworzy się folder](docs/obrazy/programy.png)

![Zdjęcie, film, Markdown i PDF otwarte spacją](docs/obrazy/podglady.png)

## Skąd ta szybkość

- **Odczyt w tle.** Podczas otwierania folderu program czyta listę plików i przygotowuje miniatury w tle. W dużych folderach zmiana sortowania również odbywa się w tle.
- **Rysuje to, co widać.** W folderze z 5000 plików to ok. 25 wierszy. Listę, drzewo, ikony i pole zmiany nazwy rysują Pliki, a nie kontrolki Windows.
- **Samo kopiuje pliki.** Cztery wątki kopiują jednocześnie, bez osobnej serii wywołań powłoki dla każdego pliku. Zajęte nazwy, zablokowane pliki, foldery systemowe i dyski sieciowe przejmuje Windows ze swoimi pytaniami.
- **Samo czyta zdjęcia.** Jeśli zdjęcie ma w środku małą kopię, program pokazuje ją. Jeśli nie, zmniejsza zdjęcie już przy odczycie. Panele w jednym oknie współdzielą pamięć miniatur i pulę wątków.
- **Ikony są gotowe w pamięci.** Eksplorator pyta inne programy o ikony i znaczniki. Pliki rysują własny zestaw.
- **Okno pojawia się od razu.** Sama animacja Windows trwa ok. ćwierć sekundy.
- **Wspólna praca.** Panele współdzielą miniatury i pulę wątków, a 7-Zip, FFmpeg i FFprobe uruchamiają się dopiero wtedy, gdy są potrzebne.

## Instalacja

1. Pobierz i uruchom instalator.
2. Windows może pokazać okno „System Windows ochronił ten komputer”, bo plik nie ma płatnego podpisu cyfrowego. Jeśli chcesz kontynuować, kliknij **Więcej informacji**, a potem **Uruchom mimo to**.
3. Wybierz, czy Pliki mają otwierać foldery i skrót Win+E.

Nowsza wersja instaluje się na starszej. Program odinstalujesz w Ustawieniach Windows, a foldery wrócą do Eksploratora.

Pliki niczego nie wysyłają. Historia i ulubione zostają w `%LOCALAPPDATA%\ExplorerRust`.

### Narzędzia do plików

- Ctrl+Shift+F szuka plików po nazwie. „Największe pliki” w lewym panelu pokazują do 500 wyników. Wyszukiwanie i ranking korzystają ze wspólnego indeksu dla tego samego zakresu. Indeks dysków lokalnych zapisuje ścieżki i rozmiary w %LOCALAPPDATA%\ExplorerRust i odświeża je w tle.
- Przeciągnij pliki z kilku folderów na „Półkę”. Możesz je przeciągnąć dalej lub spakować do ZIP przez zainstalowany 7-Zip.
- F2 na grupie otwiera podgląd zmiany nazw. Ctrl+V z obrazem w schowku tworzy PNG i pozwala od razu wpisać nazwę.
- Menu obrazów pozwala konwertować i ograniczać rozmiar. JPG, PNG, WebP i eksport SVG do PNG działają w aplikacji. Do AVIF potrzebujesz FFmpeg w PATH, a do filmów także FFprobe.

## Warto wiedzieć

- Program powstał i był testowany na 64-bitowym Windows 10. Na Windows 11 nie był sprawdzany.
- Eksplorator Windows zostaje dla pulpitu, paska zadań, Kosza i okien Otwórz/Zapisz.
- Program nie obsługuje telefonów po kablu ani znaczników OneDrive i Dropbox.
- Czytniki ekranu nie odczytują jeszcze drzewa folderów.
- Windows nadal rysuje paski przewijania, tekst w polach i menu prawego przycisku.

Wszystkie skróty i funkcje opisuje [docs/prototyp.md](docs/prototyp.md).

## Budowanie ze źródeł

Potrzebujesz Rust i Visual Studio Build Tools z narzędziami C++ do kompilacji libwebp.

```powershell
cargo build --release
```

Domyślnie kompilacja jest dostrojona do 64-bitowych procesorów z AVX2. Ustawienie zmienisz w `.cargo/config.toml`.

Kod korzysta bezpośrednio z Win32 przez [windows-rs](https://github.com/microsoft/windows-rs). Powstał z pomocą agentów AI, głównie Claude Code.

## Licencja

Autor: [adamkowalski.pl](https://adamkowalski.pl). [Licencja MIT](LICENSE): możesz używać, zmieniać i rozpowszechniać kod, także komercyjnie, pod warunkiem zachowania informacji o autorze.
