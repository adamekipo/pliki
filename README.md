# Pliki

Szybki eksplorator plików dla Windows, napisany w Rust. Jeden plik EXE, 1,4 MB, bez uprawnień administratora.

### [⬇ Pobierz instalator dla Windows (64-bit)](https://github.com/adamekipo/pliki/releases/latest/download/Pliki-instalator-x64.exe)

![Okno programu z kartami, drzewem folderów i miniaturami](docs/obrazy/okno.png)

## Podgląd pod spacją

Zaznacz plik i naciśnij spację. Zdjęcie, film, PDF, Markdown albo tekst pojawia się od razu, bez uruchamiania Acrobata czy innego programu. Strzałki przechodzą do następnego pliku.

![Podgląd zdjęcia, filmu, Markdown i PDF](docs/obrazy/podglady.png)

## Jak szybko

Pomiary z laptopa z Windows 10:

| Co | Czas |
|---|---|
| Otwarcie folderu z 47 plikami PNG | ok. 35 ms |
| Podgląd zdjęcia 24 Mpix | ok. 0,1 s |
| Podgląd PDF z 400 stronami, pierwszy raz / kolejny | 0,34 s / 0,11 s |
| Następna strona PDF | ok. 5 ms |
| Powrót do karty z 5000 plików | ok. 70 ms |
| Szukanie wśród 175 tysięcy folderów | ok. 14 ms |
| Skopiowanie 1000 małych plików | poniżej 1 s (przez Windows 3–7 s) |

Okno nigdy nie czeka na dysk. Foldery, miniatury i operacje na plikach działają w tle.

## Co potrafi

- **Karty.** Kilka projektów w jednym oknie. Po uruchomieniu wracają na miejsce.
- **Skok do folderu (Ctrl+P).** Wpisz fragment nazwy i naciśnij Enter.
- **Filtr (Ctrl+F).** Zostawia w folderze tylko pasujące pliki.
- **Drzewo, które nie gubi miejsca.** Foldery nadrzędne zostają na górze, na jeden klik.
- **Cofanie (Ctrl+Z).** Cofa kopiowanie, przenoszenie, usuwanie do Kosza i zmianę nazwy.
- **Ostatnie.** Często używane foldery i ostatnio otwierane pliki, jak w Windows.
- **Rozmiary folderów (Ctrl+Shift+S).** Pokazuje, co zajmuje miejsce.
- **Konsola jednym kliknięciem.** PowerShell albo Claude Code w bieżącym folderze.
- **Domyślny eksplorator.** Na życzenie przejmuje foldery i skrót Win+E, a po odinstalowaniu przywraca poprzednie ustawienia.

Pełny opis i lista skrótów: [docs/prototyp.md](docs/prototyp.md).

![Widok szczegółów z długością filmu](docs/obrazy/szczegoly.png)

## Instalacja

1. Pobierz instalator i go uruchom.
2. Windows może pokazać okno „System Windows ochronił ten komputer”, bo plik nie ma płatnego podpisu cyfrowego. Jeśli chcesz kontynuować, kliknij „Więcej informacji”, a potem „Uruchom mimo to”.
3. Wybierz, czy program ma być domyślnym eksploratorem.

Nowsza wersja instaluje się na starszej. Program odinstalujesz w ustawieniach Windows. Działa na 64-bitowym Windows 10, na którym powstał. Na Windows 11 nie był sprawdzany.

Program nie łączy się z internetem i nic nie wysyła. Historia i ulubione zostają w `%LOCALAPPDATA%\ExplorerRust`.

## Budowanie ze źródeł

Potrzebujesz Rust oraz Visual Studio Build Tools z narzędziami C++.

```powershell
cargo build --release
```

Domyślnie kompilacja jest dostrojona do 64-bitowych procesorów z AVX2. Ustawienie zmienisz w `.cargo/config.toml`.

Kod używa bezpośrednio Win32 przez [windows-rs](https://github.com/microsoft/windows-rs), bez Electrona i bez przeglądarki. Program powstał z pomocą agentów AI, głównie Claude Code.

## Licencja

Autor: [adamkowalski.pl](https://adamkowalski.pl). Licencja [MIT](LICENSE). Możesz używać, zmieniać i rozpowszechniać kod, także komercyjnie, pod warunkiem zachowania informacji o autorze.

## In English

**Pliki** ("Files") is a fast file explorer for Windows written in Rust: tabs, instant previews of images, videos, PDF and Markdown with the space bar, fuzzy folder jump, undo for file operations, and a single 1.4 MB EXE. The interface is in Polish.
