# Pliki

A fast file explorer for Windows, written in Rust. Runs without administrator rights or an internet connection.

Current release: **0.15.0**. It adds a fast file shelf, filename search, a largest-files ranking, batch rename preview, image conversion and clipboard PNG saving. These operations run in Rust without starting Tools.exe or WinForms.

### [⬇ Download the installer for Windows (64-bit)](https://github.com/adamekipo/pliki/releases/latest/download/Pliki-instalator-x64.exe)

[Opis po polsku](README.pl.md)

![Pliki with tabs, clickable folders in the address bar, the folder tree and thumbnails](docs/obrazy/okno.png)

"Pliki" is Polish for "files". The interface is in Polish.

## Video, 90 seconds

A short anime about waiting for files to copy, then the measured run. With sound; the narration and captions are in Polish.

https://github.com/user-attachments/assets/ef421dd5-d038-4d5d-b435-1b9c2d6be7f6

### The measured run in English, 45 seconds

One measured run of each program, side by side and in real time, recorded with the older version 0.10.0. Pliki finishes after 2 seconds. Its features fill the time Windows Explorer still needs.

https://github.com/user-attachments/assets/d3662967-1f23-4128-8649-2e81ca8f786b

## Measured against Windows Explorer

This benchmark compares Pliki 0.13.4 with Windows Explorer on the same laptop and folders, measured on 25 December 2026. The current release is 0.15.0. Each time is the median of three to six runs.

| Task | Windows Explorer | Pliki |
|---|---|---|
| Copy a folder with 5,000 documents (205 MB) | 34 s | **2.2 s** |
| Move 5,000 files to another folder | 50 s | **3.7 s** |
| Open a folder with 5,000 files | 0.37 s | **0.05 s** |
| Open a folder with 9,000 folders | 0.31 s | **0.05 s** |
| Fill the screen with thumbnails of 12-megapixel photos | 2.2 s | **0.45 s** |
| Open a new window in a folder with 5,000 files | 1.4 s | **0.29 s** |

![Bar chart of the same six results](docs/obrazy/porownanie.png)

These are screenshots from the measurements. Each column shows both programs at the same moment after the command.

![Opening a folder with photos: Pliki shows all thumbnails after 0.5 s, Windows Explorer after 2.3 s](docs/obrazy/pomiar-zdjecia.png)

![Opening 5,000 files: Pliki shows the list after 0.06 s, Windows Explorer after 0.4 s](docs/obrazy/pomiar-folder.png)

<details>
<summary>How the tests were done</summary>

- **Conditions:** the same laptop with Windows 10, Microsoft Defender on for both programs.
- **Opening and thumbnails:** a separate program sent the command, read the screen up to 60 times a second and noted when the picture stopped changing.
- **Copying and moving:** the time from Ctrl+V until the last file was in the target folder. Nothing was recorded on screen, because recording slows Windows Explorer down.
- **Order:** the two programs took turns, so neither always had the warm disk cache.
- **Photos:** each run got a new folder with 120 photos, so no thumbnails were stored from an earlier run.
- **Moving:** both folders were on the same drive.

Your times will differ with the drive, the number of files and the antivirus program.

</details>

## What works differently

| In Windows Explorer on Windows 10 | In Pliki |
|---|---|
| No tabs | Tabs. They come back after a restart |
| One folder in a window | Up to four: two or three columns, or four tiles. Drag files from one to another |
| You reach a folder through the tree, a pinned shortcut or its full path | Ctrl+P, a few letters of the name, Enter |
| The preview pane depends on the programs you have installed | Space shows photos, videos, PDF, Markdown and text in a large window. Arrows go to the next file |
| Search also goes through all subfolders | Ctrl+F narrows the open folder while you type |
| Parent folders scroll out of the tree | Parent folders stay at the top of the tree, one click away |
| The middle mouse button on a folder opens a new window | It opens a tab in the background, also from the tree and from the address bar |
| Folder sizes are in Properties, one folder at a time | Ctrl+Shift+S counts them all and sorts by size |
| The menu grows with every program you install | A short menu with file operations. Shift + right click opens the Windows one |
| A console in the folder takes a few clicks | One button opens PowerShell there, another one opens the folder in Claude, Codex or Antigravity |

![Ctrl+P finds folders by a few letters of the name](docs/obrazy/szukanie.png)

### Everyday work

- **Address bar:** click any folder in the path to go there. Click beside it, or press Ctrl+L, to type a path. File paths and names such as `%APPDATA%` work too.
- **Icon size:** Ctrl + mouse wheel goes from details up to 256 px. Each folder keeps its size and sorting.
- **Layout:** you can drag the edges of the tree, the panes and the columns. Pliki keeps the widths, the window size and its position.
- **Renaming:** Tab saves the name and goes on to the next file.
- **Keyboard:** Tab moves between the panes and the tree. Ctrl+Enter opens the selected folders in tabs.
- **After an operation:** after you delete a file, the keyboard stays at the next one. Pasted files are selected.

Copy, cut, paste, drag and drop, rename with F2, undo with Ctrl+Z, the Recycle Bin, recent files and frequent folders work the way you know them. You can also drop files on a tab or on a folder in the tree.

![Four folders in one window](docs/obrazy/panele.png)

![Choosing the AI program that opens the folder](docs/obrazy/programy.png)

![A photo, a video, a Markdown file and a PDF opened with the space bar](docs/obrazy/podglady.png)

## Where the speed comes from

- **Background loading.** Pliki reads directories, loads thumbnails, sorts large folders and searches the local index on background threads.
- **It draws what you can see.** In a folder with 5,000 files that is about 25 rows. The list, the tree, the icons and the rename field are drawn by Pliki, not by Windows controls.
- **It copies files itself.** Four threads copy at the same time, without a separate round of shell calls for each file. Name conflicts, locked files, system folders and network drives go to Windows, which asks its usual questions.
- **It reads photos itself.** If a photo has a small copy inside, Pliki shows that one. If not, it scales the photo down while reading it. Panes in a window share a thumbnail cache and worker pool.
- **Icons are ready in memory.** Windows Explorer asks other programs for icons and overlays. Pliki draws its own set.
- **No fade when a window opens.** The Windows animation alone takes about a quarter of a second.
- **Shared work.** Panes share thumbnails and worker threads; 7-Zip, FFmpeg and FFprobe start only when a feature needs them.

## Install

1. Download and run the installer.
2. Windows may show "Windows protected your PC", because the file has no paid digital signature. To continue, click **More info**, then **Run anyway**.
3. Choose whether Pliki should open your folders and the Win+E shortcut.

A newer version installs over the old one. You can uninstall Pliki in Windows Settings, and folders go back to Windows Explorer.

Pliki sends nothing. History and favourites stay in `%LOCALAPPDATA%\ExplorerRust`.

### File tools

- Ctrl+Shift+F searches by filename. Largest Files in the sidebar lists up to 500 results. Search and Largest Files share an index for each scope. The local drive index stores paths and sizes in %LOCALAPPDATA%\ExplorerRust and refreshes in the background.
- Drag items from multiple folders onto the shelf. Drag them out together or create a ZIP with an installed copy of 7-Zip.
- Press F2 on a selection to preview a batch rename. Paste a clipboard image with Ctrl+V to save a PNG and edit its name.
- Right-click images to convert them or set a size limit. JPG, PNG, WebP and SVG to PNG are built in. AVIF requires FFmpeg on PATH. Video compression also requires FFprobe.

## Good to know

- Pliki was built and tested on 64-bit Windows 10. It hasn't been tested on Windows 11.
- Windows Explorer stays for the desktop, the taskbar, the Recycle Bin and Open/Save windows.
- Phones connected by cable and OneDrive or Dropbox status marks aren't supported.
- Screen readers can't read the folder tree yet.
- Windows still draws the scroll bars, the text inside input fields and the right-click menu.

All shortcuts and features are described in [docs/prototyp.md](docs/prototyp.md) (in Polish).

## Build from source

You need Rust and Visual Studio Build Tools with the C++ tools to compile libwebp.

```powershell
cargo build --release
```

The default build is tuned for 64-bit processors with AVX2. You can change that in `.cargo/config.toml`.

The code calls Win32 directly through [windows-rs](https://github.com/microsoft/windows-rs). It was written with AI agents, mainly Claude Code.

## Licence

Author: [adamkowalski.pl](https://adamkowalski.pl). [MIT licence](LICENSE): use, change and share the code, also commercially, as long as you keep the author's name.
