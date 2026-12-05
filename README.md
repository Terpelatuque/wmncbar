# wnmcbar

> **Ultra-lightweight macOS Sequoia-style Menu Bar & Taskbar companion for Windows 11** — 100% Pure Rust (`Win32` + `Direct2D/DirectWrite` + `DWM Acrylic`), zero external runtime dependencies, ~460 KB single `.exe`.

[🇬🇧 English](#-english) · [🇮🇩 Bahasa Indonesia](#-bahasa-indonesia) · [🗺️ v2 Roadmap](ROADMAP.md)

![wnmcbar Desktop Overview](docs/screenshots/01-hero-desktop.png)

---

## 🇬🇧 English

### Key Features

- **Hide Windows Taskbar Mode (Default)**
  - Keeps `explorer.exe` running so **Windows 11 Snap Layouts (`Win+Z` & Maximize hover), Snap Assist, `Win+Tab`, modern `Alt+Tab`, Start Menu, and Notification Center stay 100% functional**.
  - Hides the primary Taskbar (`Shell_TrayWnd`) and all secondary monitor Taskbars (`Shell_SecondaryTrayWnd`), reclaiming the bottom 48 px of every screen.
  - Automatically restores Windows Taskbars cleanly on exit or when switching to *Companion Mode*.
- **Full Dual / Multi-Monitor Support (macOS Sequoia Style)**
  - Automatically detects all monitors (with per-monitor DPI scaling) and mounts a 28 px Acrylic Menu Bar at the top of each display.
  - Active monitor renders at 100% contrast; inactive monitors dim subtly (62%) just like macOS.
  - Dropdowns, Control Center (with per-monitor Display Brightness sliders), and native flyouts open on the clicked monitor.
  - **Per-Monitor Fullscreen Auto-Hide**: Fullscreen games/videos on Monitor 2 only hide Monitor 2's bar while Monitor 1 remains visible.
  - Supports display hotplug (`WM_DISPLAYCHANGE` / `WM_DPICHANGED`) and **`Ctrl + Alt + M`** (*Move to Next Monitor*).
- **Global Menu, Active App & Window Switcher**
  - Extracts native Win32 menus (`HMENU`) and modern UI Automation menus (`IUIAutomation`) without stealing window focus (`WS_EX_NOACTIVATE`).
  - Built-in **Window** switcher to focus, minimize, maximize, or move windows across monitors.
- **Background Apps / System Tray (`⌄` + Pinned Icons)**
  - Displays active Windows background tray apps to the left of the Wi-Fi icon.
  - **Double-click** pinned bar icons or items in the `⌄` background app list to open/focus the app.
  - **Right-click** any pinned icon or background app row for quick options (*Open*, *Pin to Bar* / *Move to Overflow (⌄)*, *Quit*), or manage pins via `⌄ → Pin Icons on Bar`.
- **Control Center, Now Playing & Native Windows Controls**
  - **Wi-Fi**, **Bluetooth**, **Battery** (PC vs. laptop auto-detection + green fill & ⚡ lightning icon while charging), **CoreAudio Volume** (scroll directly over the icon), **Display Brightness**, and **Now Playing (WinRT GSMTC)**.
  - **Press & hold (450 ms)** or **right-click** Control Center cards to open native Windows panels (`ms-availablenetworks:` Wi-Fi list, Bluetooth, Display, Sound, App Volume).
  - **Unified Bell + Clock**: Click the notification bell or clock to open native Windows Notification Center & Calendar (`Win + N`).
  - **Windows Controls & Taskbar at Top**: Enabled by default under *Start Menu → Taskbar & Shell Mode*, snapping native Windows flyouts (`Win + N`, Wi-Fi list) right below `wnmcbar`.
- **Custom Start Icon (Open-Source Default)**
  - Uses an open-source **Bento Grid** icon by default, with built-in **Command Clover (`⌘`)**, **Classic Apple**, or your own `.ico` / `.png` file (*Start Menu → Start Icon → Choose Custom Icon...* or drop `icon.ico` next to `wnmcbar.exe`).

### Screenshots

| Start & Global Menu | Control Center |
| :---: | :---: |
| ![Start & Global Menu](docs/screenshots/02-start-and-global-menu.png) | ![Control Center](docs/screenshots/03-control-center.png) |

| Background Apps Tray (`⌄`) | Native Top Flyouts (`Win + N`) |
| :---: | :---: |
| ![Background Apps Tray](docs/screenshots/04-tray-background-apps.png) | ![Native Top Flyouts](docs/screenshots/05-top-native-flyouts.png) |

### Build & CLI Flags

Requires Rust (MSVC toolchain on Windows 10/11).

```powershell
cargo build --release
```

Output binary: `target\release\wnmcbar.exe`

| Flag | Description |
| :--- | :--- |
| `wnmcbar.exe` | Launch with the last saved mode (default: **Hide Taskbar Mode**) |
| `--hide-taskbar` | Start in *Hide Taskbar Mode* (Taskbar hidden, Snap Layouts intact) |
| `--companion` | Start in *Companion Mode* (keep Windows Taskbar visible) |
| `--shell` | Start in *Full Shell Mode* (stops `explorer.exe`, renders desktop wallpaper) |
| `--restore-explorer` | Emergency restore: unhide all Taskbars and restart `explorer.exe` |
| `--quit` | Cleanly close the running `wnmcbar` instance (restores Taskbars) |
| `--log` | Write diagnostic logs to `wnmcbar.log` next to the executable |

### Global Keyboard Shortcuts

- `Ctrl + Alt + Shift + E` — **Panic Hotkey**: Immediately restore Windows Taskbar & `explorer.exe`.
- `Ctrl + Alt + M` — Move the active window to the next monitor.
- `Ctrl + Alt + R` — Open the Windows *Run* dialog.
- `Ctrl + Alt + E` — Open *File Explorer*.

### Custom Start Icon Guide (`.ico` / `.png`)

| Parameter | Recommendation |
| :--- | :--- |
| **Format** | `.ico` (multi-size) or `.png` (32-bit ARGB, transparent background) |
| **Aspect Ratio** | **1:1 (square)** |
| **Best `.ico` sizes** | Multi-size **`16×16`, `24×24`, `32×32`, `48×48` px** (`wnmcbar` auto-picks the sharpest frame for your monitor DPI: 100% = 16 px, 125% = 20 px, 150% = 24 px, 200% = 32 px) |
| **Single-image size** | **`32×32` px** or **`64×64` px** (up to `128×128` px) |
| **Visual padding** | Leave **~1–2 px** transparent margin on each side (~10%) so it aligns cleanly in the 28 px bar |
| **File size** | Ideally **< 50 KB** |
| **How to apply** | Pick via *Start Menu → Start Icon → Choose Custom Icon...*, or save as **`icon.ico`** next to `wnmcbar.exe` (auto-loads on startup) |

### Known Limitations & v2 Roadmap

See [ROADMAP.md](ROADMAP.md) for the full v2 list, including:
- **Live dynamic tray icons (`nvcontainer` dGPU status, ThrottleStop badges)**: Currently v0.1 displays static Registry `IconSnapshot` PNGs; v2 will intercept `Shell_NotifyIcon` `NIM_MODIFY` updates for real-time icon/tooltip changes.
- **Tray-only double-click callbacks (IDM, etc.)**: Apps like **Internet Download Manager** rely on `Shell_NotifyIcon` `uCallbackMessage` (`WM_LBUTTONDBLCLK`) rather than exposing a standard top-level window; v2 will forward callback messages directly to tray owner HWNDs and support native per-app tray right-click menus.

---

## 🇮🇩 Bahasa Indonesia

### Fitur Utama

- **Mode Default — Hide Windows Taskbar**
  - Menjaga `explorer.exe` tetap hidup sehingga **Windows 11 Snap Layouts (`Win+Z` & hover Maximize), Snap Assist, `Win+Tab`, `Alt+Tab` modern, Start Menu, dan Notification Center tetap berfungsi 100% normal**.
  - Menyembunyikan Taskbar utama (`Shell_TrayWnd`) beserta semua Taskbar monitor kedua (`Shell_SecondaryTrayWnd`) dan membebaskan ruang 48 px di bagian bawah setiap layar.
  - Otomatis mengembalikan Taskbar Windows saat `wnmcbar` ditutup atau saat berpindah ke *Companion Mode*.
- **Dukungan Dual / Multi-Monitor Penuh (ala macOS Sequoia)**
  - Otomatis mendeteksi semua monitor aktif (beserta resolusi & DPI masing-masing) dan memasang Menu Bar Acrylic 28 px di bagian atas setiap layar.
  - Monitor aktif tampil penuh (100% kontras), sedangkan monitor tidak aktif meredup halus (62%) seperti macOS asli.
  - Dropdown, Control Center (termasuk slider Brightness per monitor), dan flyout muncul langsung di monitor yang diklik.
  - **Auto-Hide Fullscreen Per-Monitor**: Game/video fullscreen di Monitor 2 hanya menyembunyikan bar di Monitor 2, sementara bar di Monitor 1 tetap aktif.
  - Mendukung hotplug monitor (`WM_DISPLAYCHANGE` / `WM_DPICHANGED`) serta pintasan **`Ctrl + Alt + M`** (*Move to Next Monitor*).
- **Global Menu, Active App & Window Switcher**
  - Mengekstrak menu aplikasi Win32 (`HMENU`) dan modern UI Automation (`IUIAutomation`) tanpa mencuri fokus jendela (`WS_EX_NOACTIVATE`).
  - Menu **Window** bawaan untuk pindah fokus, minimize, maximize, atau memindahkan jendela antar monitor.
- **Background Apps / System Tray (`⌄` + Ikon Pin)**
  - Menampilkan aplikasi background Windows yang sedang aktif tepat di sebelah kiri ikon Wi-Fi.
  - **Klik dua kali** ikon yang dipin di bar maupun baris di daftar `⌄` untuk membuka/memfokuskan aplikasi.
  - **Klik kanan** ikon di bar maupun baris aplikasi di daftar `⌄` untuk membuka opsi (*Open*, *Pin to Bar* / *Move to Overflow (⌄)*, *Quit*), atau atur pin lewat `⌄ → Pin Icons on Bar`.
- **Control Center, Now Playing & Kontrol Native Windows**
  - **Wi-Fi**, **Bluetooth**, **Baterai** (deteksi otomatis PC vs laptop + indikator hijau & ikon petir ⚡ saat dicas), **CoreAudio Volume** (scroll langsung di ikon), **Display Brightness**, dan **Now Playing (WinRT GSMTC)**.
  - **Tekan & tahan (450 ms)** atau **klik kanan** kartu Control Center untuk membuka panel native Windows (daftar Wi-Fi `ms-availablenetworks:`, Bluetooth, Display, Sound, App Volume).
  - **Notification Center & Kalender Native (Lonceng + Jam)**: Klik ikon lonceng atau jam untuk membuka Notification Center & Kalender native Windows (`Win + N`).
  - **Windows Controls & Taskbar at Top**: Aktif default lewat *Start Menu → Taskbar & Shell Mode* agar flyout native Windows (`Win + N`, daftar Wi-Fi) muncul dari atas tepat di bawah `wnmcbar`.
- **Custom Start Icon (Default Open-Source)**
  - Menggunakan ikon **Bento Grid** open-source secara default, dengan pilihan **Command Clover (`⌘`)**, **Classic Apple**, atau file `.ico`/`.png` sendiri (*Start Menu → Start Icon → Choose Custom Icon...* atau letakkan `icon.ico` di samping `wnmcbar.exe`).

### Cara Build & Flag CLI

Membutuhkan Rust (toolchain MSVC di Windows 10/11).

```powershell
cargo build --release
```

Hasil binary: `target\release\wnmcbar.exe`

| Flag | Fungsi |
| :--- | :--- |
| `wnmcbar.exe` | Jalan dengan mode terakhir tersimpan (default: **Hide Taskbar Mode**) |
| `--hide-taskbar` | Paksa mulai di *Hide Taskbar Mode* (Taskbar tersembunyi, Snap Layouts aktif) |
| `--companion` | Mulai di *Companion Mode* (Taskbar Windows tetap tampil) |
| `--shell` | Mulai di *Full Shell Mode* (`explorer.exe` dimatikan, wallpaper dirender `wnmcbar`) |
| `--restore-explorer` | Pemulihan darurat: tampilkan kembali semua Taskbar & jalankan `explorer.exe` |
| `--quit` | Tutup `wnmcbar` secara bersih (mengembalikan Taskbar otomatis) |
| `--log` | Tulis log diagnostik ke `wnmcbar.log` di folder yang sama |

### Pintasan Keyboard Global

- `Ctrl + Alt + Shift + E` — **Panic Hotkey**: Pulihkan Taskbar & `explorer.exe` seketika.
- `Ctrl + Alt + M` — Pindahkan jendela aktif ke monitor berikutnya (*Move to Next Monitor*).
- `Ctrl + Alt + R` — Buka dialog *Run Command*.
- `Ctrl + Alt + E` — Buka jendela *File Explorer*.

### Panduan Custom Start Icon (`.ico` / `.png`)

| Parameter | Rekomendasi |
| :--- | :--- |
| **Format** | `.ico` (multi-size) atau `.png` (32-bit ARGB, background transparan) |
| **Rasio** | **1:1 (persegi)** |
| **Resolusi `.ico` terbaik** | Multi-size **`16×16`, `24×24`, `32×32`, `48×48` px** (`wnmcbar` otomatis memilih frame paling tajam sesuai DPI monitor: 100% = 16 px, 125% = 20 px, 150% = 24 px, 200% = 32 px) |
| **Resolusi single image** | **`32×32` px** atau **`64×64` px** (maksimal ideal `128×128` px) |
| **Padding visual** | Sisakan **~1–2 px** ruang kosong tiap sisi (~10%) agar proporsional di bar 28 px |
| **Ukuran file** | Ideal **< 50 KB** |
| **Cara pasang** | Pilih lewat *Start Menu → Start Icon → Choose Custom Icon...*, atau simpan sebagai **`icon.ico`** di folder yang sama dengan `wnmcbar.exe` (auto-load saat startup) |

### Catatan Limitasi & Roadmap v2

Lihat [ROADMAP.md](ROADMAP.md) untuk daftar lengkap v2, termasuk:
- **Fix bug `nvcontainer` (indikator dGPU aktif/tidak aktif) & ikon tray dinamis**: Di v0.1, ikon tray masih memakai snapshot PNG statis dari Registry; di v2 akan memakai relay `Shell_NotifyIcon` (`NIM_MODIFY`) agar ikon status dGPU NVIDIA dan badge suhu live selalu ter-update real-time.
- **Fix IDM & aplikasi tray tidak terbuka saat klik 2x**: Aplikasi seperti **Internet Download Manager** membutuhkan pesan `uCallbackMessage` (`WM_LBUTTONDBLCLK`) langsung ke `HWND` tray pemiliknya; v2 akan meneruskan callback asli tersebut beserta dukungan menu klik-kanan internal tiap aplikasi.

---

## License

MIT License — see [LICENSE](LICENSE).
