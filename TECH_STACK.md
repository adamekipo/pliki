# Stack technologiczny

Ostatnia aktualizacja: 2026-12-26

## Potwierdzony stack produktu

- Rust 2024, Windows 10 x64 MSVC. Pakiet Cargo `explorer-rust` 0.15.0, profil release z thin LTO, kompilacja pod procesory z AVX2 (`target-cpu=x86-64-v3` w `.cargo/config.toml`). Zobacz `Cargo.toml`, `Cargo.lock`.
- Od 0.15.0 narzędzia są częścią procesu Rust. Moduły src/toolbox.rs i src/toolbox/ obsługują półkę, wyszukiwanie i ranking plików, hurtowe zmiany nazw, zapis ze schowka oraz multimedia. Okna Win32 mają osobne pętle komunikatów i wirtualne listy. Indeks jest wspólny dla okien o tym samym zakresie w procesie. Pełny indeks dysków lokalnych zapisuje nazwy, ścieżki i rozmiary w %LOCALAPPDATA%\ExplorerRust\file-index-v1.txt. Zmiany przekazuje src/watch.rs. Półka zachowuje zgodność z shelf.txt.
- Biblioteki image, webp (libwebp-sys) i imagesize w Cargo.toml służą do konwersji JPG, PNG i WebP oraz odczytu wymiarów. AVIF wymaga ffmpeg.exe w PATH. Kompresja wideo wymaga ffmpeg.exe i ffprobe.exe, pakowanie z półki wymaga 7z.exe. Narzędzia zewnętrzne są uruchamiane na żądanie. Skrypt .\tools\test_tools.ps1 uruchamia testy Rust w release na danych z test_workspace.ps1 -Large i sprawdza archiwa przez .NET tylko w teście.
- `src/menu.rs` obsługuje WM_CONTEXTMENU przez SetWindowSubclass, buduje menu Win32 i wywołuje operacje powłoki na żądanie. Opcjonalne programy 7-Zip `7zFM.exe` i `7zG.exe` wykryto w `C:\Program Files\7-Zip`. `src/sidebar.rs` i `src/sidebar/tree.rs` to własne okno drzewa (klasa `PlikiDrzewo`), bez TreeView: gałęzie czytają wątki, rysowane są tylko widoczne wiersze.
- Własne ulubione i historia w JSON przez serde_json, skróty Windows przez IShellLinkW. Obsługuje je `src/places.rs`.
- Panele: `src/panes.rs` trzyma do czterech list obok siebie, ze wspólną pamięcią miniatur i pulą pracowników w procesie. `App::list()` oddaje aktywną, `App::lists()` wszystkie. Układ zapisuje `panes.json`.
- Lista plików: `src/list.rs` to wirtualny Win32 ListView, z którego zostały zaznaczenie, klawiatura, przewijanie i przeciąganie. Wiersze, kafelki, nagłówek, ramkę zaznaczania i pole nazwy rysuje i obsługuje aplikacja (`src/list/paint.rs`, `header.rs`, `frame.rs`, `editor.rs`), z pamięcią 64 ostatnich folderów. `src/disk.rs` czyta foldery przez FindFirstFileExW i sortuje. `src/work.rs` uruchamia na żądanie jedną pulę od 2 do 16 wątków na miniatury (JPG i PNG czyta samodzielnie przez WIC), obrazki z plików programów i długości nagrań. `src/icons.rs` rysuje ikony typów i zna ich nazwy, bez ikon Windows. `src/drop.rs` przyjmuje pliki upuszczane na listę, karty i drzewo i oddaje je do `src/jobs.rs`. `src/jobs.rs` wykonuje operacje na plikach przez IFileOperation w osobnym wątku i zapisuje kroki do cofnięcia (IFileOperationProgressSink). `src/copy.rs` kopiuje (CopyFileExW, 4 wątki), przenosi (MoveFileExW) i trwale usuwa pliki na dyskach lokalnych, resztę oddaje IFileOperation. `src/setup.rs` instaluje, aktualizuje i odinstalowuje program (rejestr HKCU, TaskDialog). Zmiany na dyskach wewnętrznych śledzi ReadDirectoryChangesW w src/watch.rs, a pozostałe lokalizacje obsługuje SHChangeNotifyRegister.
- Zmiany z innych programów: `src/watch.rs`, jeden wątek z ReadDirectoryChangesW na dysk wbudowany (funkcje `Win32_System_IO` i `Win32_System_Ioctl` w `Cargo.toml`), pozostałe dyski przez SHChangeNotifyRegister.
- Karta graficzna w gotowości: `src/awake.rs`, zegar okna rysujący jeden punkt co 15 ms w czasie używania (`Win32_System_Power`, `Win32_System_SystemInformation`).
- Podgląd pod spacją: `src/preview.rs` i `src/preview/`. Obrazy rastrowe czyta WIC od razu w rozmiarze okna (`image.rs`), SVG renderuje `resvg` 0.51.0 w rozmiarze podglądu lub miniatury (`svg.rs`, zależność w `Cargo.toml`), PDF rysuje Windows.Data.Pdf, filmy i dźwięk odtwarza MFPlay ładowany dopiero przy użyciu (`play.rs`), Markdown zamienia na RTF biblioteka pulldown-cmark 0.13 (`markdown.rs`) i pokazuje kontrolka RichEdit.
- Karty: `src/tabs.rs`, zapis w `tabs.json`. Filtr: `src/filter.rs`. Skok do folderu: `src/jump.rs` i `src/jump/index.rs`, spis w `folders.txt`. Rozmiary folderów: `src/sizes.rs`.
- GUI Win32 i Windows Shell przez windows-rs 0.62.2. `src/main.rs` obsługuje okno, `src/shell.rs` wywołuje menu i operacje powłoki na żądanie, `src/sidebar.rs` pobiera dyski i korzysta z serde_json do odczytu lokalnej konfiguracji Dropboxa. `build.rs` osadza `app.manifest` przez linker MSVC.
- Wygląd: `src/theme.rs` rysuje przez GDI i GDI+ (zaokrąglenia), ikony z czcionki Segoe MDL2 Assets. Własny pasek tytułu przez WM_NCCALCSIZE i WM_NCHITTEST w `src/main.rs`. `build.rs` osadza `assets/pliki.ico` i informacje o wersji (VERSIONINFO) jako plik .res, bez rc.exe.
- Uruchomienie przez `Pliki.exe` lub `cargo run --release`. Opcjonalny argument to ścieżka folderu. `cargo build --release --locked` generuje `target\release\explorer-rust.exe`. Kopię w katalogu głównym odświeża `Copy-Item .\target\release\explorer-rust.exe .\Pliki.exe`.

*Zasada dla agenta: nie wpisuj języka, frameworka, bazy danych ani hostingu na podstawie domysłów lub samej nazwy projektu. Uzupełnij tę sekcję dopiero po znalezieniu faktycznych plików projektu (np. `package.json`, `pyproject.toml`, `requirements.txt`, `composer.json`, `Cargo.toml`, `Dockerfile` itp.).*

## Narzędzia developerskie i pomocnicze — poza stackiem produktu

- Python 3 ze standardową biblioteką. `python tools/session_context.py` wypisuje stan i dwa najnowsze wpisy historii w UTF-8.
- Windows PowerShell. `.\tools\test_workspace.ps1` tworzy dane testowe, `-Large` dodaje 5000 plików, a `-Clean $katalog` sprząta wskazany zestaw.
- Lokalny Rust 1.100.1, Cargo, rustfmt i Clippy w ignorowanym `.tools`. W bieżącej sesji PowerShell wykonaj `.\tools\rust-env.ps1` przed użyciem Cargo. Na komputerze wykryto VS 2019 Build Tools i Windows SDK 10.0.19041.0.
- Git, gałąź `main`. Tag `v0.1.2` to stan przed zmianą wyglądu. Do pliku EXE wracasz przez przebudowę danej wersji.
- `.\tools\release.ps1` buduje wydanie, skanuje je Defenderem (MpCmdRun) i zapisuje w ignorowanym katalogu `Wydania` dwa instalatory: dostrojony do tego komputera i `Pliki-instalator-x64.exe` dla dowolnego procesora 64-bitowego.
- `.\tools\screenshot.ps1` zapisuje obraz okna. `python tools/make_icon.py` tworzy ikonę i wymaga Pillow (sprawdzono 11.2.1).
- `.\tools\check.ps1` wykonuje fmt, check (sam program, bez funkcji Windows dodanych dla testów), clippy i test. Testy okna w trybie release uruchamia `.\tools\window_tests.ps1`, opis w `docs/prototyp.md`. Oba sprawdzono na Windows 10.

- Pomocniczy skrypt `tools/record_session.py` (wykorzystuje wyłącznie standardową bibliotekę Python 3, bez zewnętrznych zależności pip). Służy do automatycznego dopisywania podsumowań sesji do `SESSION_HISTORY.md`.

## Zasada weryfikacji i aktualizacji

Gdy powstanie kod lub zmieni się konfiguracja środowiska, zapisz w tym pliku wyłącznie potwierdzone fakty:
1. **Warstwa / Rola** (np. Frontend, Backend, Baza danych, Narzędzia CLI).
2. **Technologia i wersja** (jeśli znana z manifestu).
3. **Plik dowodowy** (np. `package.json`, `requirements.txt`).
4. **Komendy uruchomieniowe i testowe** (np. `npm run dev`, `pytest`).
5. **Data weryfikacji**.

Nie kopiuj całych list zależności — odnotowuj wyłącznie kluczowe technologie i biblioteki bazowe.
