# wnmcbar Roadmap (v2)

[🇬🇧 English](#-english) · [🇮🇩 Bahasa Indonesia](#-bahasa-indonesia)

---

## 🇬🇧 English

### 1. Live System Tray Protocol Relay (`Shell_NotifyIcon` / `WM_COPYDATA`)
Currently (v0.1), `wnmcbar` reads active tray metadata and static PNG snapshots from `HKCU\Control Panel\NotifyIconSettings` and activates apps via top-level window enumeration / `ShellExecuteW`. In **v2**, we plan to intercept/relay native `Shell_NotifyIcon` (`NIM_ADD` / `NIM_MODIFY` / `NIM_DELETE`) notifications directly:

- [ ] **Fix `nvcontainer` & live dynamic tray icons**: Render real-time `NIM_MODIFY` `HICON` & tooltip updates (such as **NVIDIA GPU Activity** switching between inactive grey and active dGPU color/program count, or **ThrottleStop** live CPU/GPU temperature badges) instead of static Registry `IconSnapshot` PNGs.
- [ ] **Fix Internet Download Manager (IDM) & tray-only app double-click opening**: Forward native `uCallbackMessage` (`WM_LBUTTONDBLCLK`, `WM_LBUTTONUP`, `NIN_SELECT`) directly to each tray icon's registered owner `HWND` so apps like **IDM (`IDMan.exe`)** and other tray-only utilities reliably restore their window on double-click.
- [ ] **Native per-app tray right-click menus**: Relay `WM_RBUTTONUP` / `WM_CONTEXTMENU` to the tray owner `HWND` so apps can display their own native context menus alongside `wnmcbar`'s *Pin / Move to Overflow / Quit* controls.

### 2. Tray & Shell Polish
- [ ] **Filter / Hide noisy system host entries**: Allow hiding utility hosts (e.g. `rundll32`, `nvcontainer`) from the overflow list cleanly.
- [ ] **Extra background app actions**: Add *Open File Location* (`explorer.exe /select`) in the background app right-click menu.
- [ ] **Companion Mode live taskbar edge refresh**: Apply `StuckRects3` top/bottom position changes cleanly without requiring a manual `explorer.exe` restart.

---

## 🇮🇩 Bahasa Indonesia

### 1. Relay Protokol System Tray Real-Time (`Shell_NotifyIcon` / `WM_COPYDATA`)
Saat ini (v0.1), `wnmcbar` membaca daftar ikon tray aktif beserta snapshot PNG statis dari `HKCU\Control Panel\NotifyIconSettings` dan membuka aplikasi via enumerasi jendela / `ShellExecuteW`. Di **v2**, kita akan menangani notifikasi `Shell_NotifyIcon` (`NIM_ADD` / `NIM_MODIFY` / `NIM_DELETE`) secara langsung:

- [ ] **Perbaikan bug `nvcontainer` & ikon tray dinamis real-time**: Menampilkan perubahan `HICON` & tooltip `NIM_MODIFY` secara langsung (seperti ikon **NVIDIA GPU Activity** yang berubah sesuai status dGPU aktif/tidak aktif, maupun badge angka suhu **ThrottleStop** secara live) alih-alih snapshot PNG statis di Registry.
- [ ] **Perbaikan Internet Download Manager (IDM) & app tray lain saat klik 2x**: Meneruskan pesan asli `uCallbackMessage` (`WM_LBUTTONDBLCLK`, `WM_LBUTTONUP`, `NIN_SELECT`) langsung ke `HWND` pemilik ikon tray, sehingga aplikasi seperti **IDM (`IDMan.exe`)** dan utilitas tray lain bisa langsung terbuka saat diklik dua kali.
- [ ] **Menu klik-kanan asli per aplikasi tray**: Meneruskan `WM_RBUTTONUP` / `WM_CONTEXTMENU` ke `HWND` pemilik ikon agar aplikasi dapat memunculkan menu konteks bawaannya di samping opsi *Pin / Move to Overflow / Quit* milik `wnmcbar`.

### 2. Penyempurnaan Tray & Shell
- [ ] **Filter / sembunyikan proses host sistem**: Opsi menyembunyikan proses host seperti `rundll32` dari daftar background app agar lebih rapi.
- [ ] **Opsi tambahan klik kanan background app**: Tambahkan *Open File Location* (`explorer.exe /select`) di menu opsi daftar background app.
- [ ] **Refresh posisi Taskbar langsung di Companion Mode**: Menerapkan perubahan posisi Taskbar atas/bawah (`StuckRects3`) tanpa perlu restart `explorer.exe` manual.
