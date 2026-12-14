<div align="center">
  <img src="app-icon.png" alt="Vector Browser (YAB) Logo" width="110" />

  <h1>Vector Browser (YAB)</h1>

  <p>
    <strong>A blazing-fast, distraction-free, dual-control desktop browser for Linux — built for humans and AI agents alike.</strong>
  </p>

  <p>
    <a href="https://www.gnu.org/licenses/gpl-3.0"><img src="https://img.shields.io/badge/License-GPLv3-blue.svg" alt="License: GPL v3" /></a>
    <img src="https://img.shields.io/badge/Version-0.1.16-brightgreen.svg" alt="Version 0.1.16" />
    <img src="https://img.shields.io/badge/Built%20with-Tauri%20v2%20%2B%20Rust-orange.svg" alt="Tauri v2 + Rust" />
    <img src="https://img.shields.io/badge/Frontend-Angular%2022-dd0031.svg" alt="Angular 22" />
    <img src="https://img.shields.io/badge/MCP-Native%20Server%20(:3567)-8A2BE2.svg" alt="MCP Native Server" />
    <img src="https://img.shields.io/badge/Platform-Linux%20(WebKitGTK)-informational.svg" alt="Linux WebKitGTK" />
  </p>
</div>

---

## Why Vector Browser?

Modern browsers are bloated, noisy, and blind to AI workflows. **Vector Browser (YAB)** strips away the clutter and reimagines browsing from the ground up with **Rust**, **Tauri v2**, **WebKitGTK**, and **Angular 22**:

- **Zero Chrome Clutter:** Full-bleed viewport with a sleek edge-triggered tab & address drawer that stays out of your way until you need it.
- **Native AI Co-Browsing via MCP:** Built-in **Model Context Protocol (MCP)** server (`http://127.0.0.1:3567/sse`) lets AI assistants inspect live semantic DOMs, click, type, scroll, and navigate inside your authenticated sessions — no headless browser hacks or brittle scrapers required.
- **Native Content-Filter AdBlocker:** Powered directly by WebKitGTK's `WebKitUserContentFilterStore` (C++/Rust level), blocking ads, trackers, and video overlays before they even hit the renderer.
- **Privacy & Security First:** Encrypted local credential vault (`ChaCha20-Poly1305` + OS Keyring), local SQLite session storage, and 100% open-source under **GPLv3**.

---

## Key Features

### Dual-Control AI Automation (Built-in MCP Server)
Vector Browser ships with an embedded **Axum** HTTP/SSE JSON-RPC 2.0 MCP server on port `3567`:
- `browser_open_tab` / `browser_close_tab` — Programmatic tab lifecycle management.
- `browser_get_page_content` — Extracts clean text or a semantic DOM tree with interactive element references (`e1`, `e2`, ...).
- `browser_interact` — Performs real `click`, `type`, `scroll`, and `hover` actions with SPA-compatible DOM event dispatch (React, Angular, Vue).
- Runs inside your **live browser session**, preserving cookies, logins, and state.

### Distraction-Free Edge-Drawer UI
- **12px Edge Trigger:** Hover the left screen edge (200ms) or press `Ctrl+T` to slide out the transparent overlay drawer.
- **Auto-Hide:** Automatically closes 5 seconds after your cursor leaves the drawer.
- **Drag & Drop Tab Reordering:** Reorder tabs seamlessly with automatic session persistence.
- **Background Tabs:** `Ctrl+Click` or middle-click opens links in background tabs without stealing focus, confirmed by a subtle 3-second toast.
- **Per-Tab Isolated & Persisted Zoom:** Zoom levels (`Ctrl++` / `Ctrl+-`) are isolated per tab and saved to SQLite across restarts.

### Native High-Speed AdBlocker
- Compiles **EasyList** and **EasyList Hebrew / AdGuard Israeli List** JSON rules into native WebKit binary content filters (`~/.local/share/yab/adblock/`).
- Blocks XHR/Fetch ad requests, tracking scripts, ad iframes, Taboola/Outbrain widgets, and VAST/VPAID overlays.
- **Background Auto-Updater & Hot-Reload:** Updates filter lists asynchronously without restarting the browser.

### Linux Desktop & PWA Integration
- **Progressive Web Apps (PWA):** Intercepts `beforeinstallprompt`, extracts app icons, generates native `.desktop` launchers, and includes a built-in PWA manager.
- **Desktop Notifications:** Bridges WebKit `show-notification` signals to native Linux notifications (`notify-send` / D-Bus) — clicking a notification restores and focuses the exact originating tab.
- **Encrypted Credential Vault:** Stores credentials securely using `chacha20poly1305` and the system secret service (`keyring`).
- **Hardware Acceleration & Media Sanity:** Enforces WebGL & GPU acceleration while automatically stripping intrusive `autoplay` and `preload` attributes without breaking web audio players.
- **Built-in Essentials:** Session restore, Find-in-Page (`Ctrl+F`), Download manager, Print support, DevTools (`F12`), and Single-Instance enforcement.

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl + T` | Toggle tab & address drawer / New tab |
| `Ctrl + S` | Capture webview screenshot to clipboard |
| `Ctrl + F` | Open Find-in-Page bar |
| `Ctrl + +` / `Ctrl + -` | Zoom in / out (isolated per tab) |
| `Ctrl + Click` / `Middle Click` | Open link in background tab |
| `F11` | Toggle fullscreen |
| `F12` | Toggle WebKit Developer Tools |
| `Esc` | Exit fullscreen, close drawer, or close Find bar |

---

## Tech Stack

| Layer | Technology |
| :--- | :--- |
| **Desktop Shell & IPC** | [Tauri v2](https://v2.tauri.app/) (Rust 2024 Edition) |
| **Rendering Engine** | WebKitGTK (`webkit2gtk`, `gtk`, `gdk`) |
| **Frontend UI** | [Angular 22](https://angular.dev/) + RxJS |
| **MCP Server** | [Axum 0.8](https://github.com/tokio-rs/axum) + Tokio (SSE / JSON-RPC 2.0 on `:3567`) |
| **Persistence** | SQLite (`rusqlite` bundled) |
| **Cryptography** | `chacha20poly1305` + OS Keyring (`keyring`) |

---

## Getting Started

### Prerequisites (Debian / Ubuntu / Linux Mint)

Ensure Rust, Node.js (via NVM or system), and WebKitGTK/Tauri build dependencies are installed:

```bash
sudo apt update
sudo apt install -y \
  libwebkit2gtk-4.1-dev \
  build-essential \
  curl \
  wget \
  file \
  libxdo-dev \
  libssl-dev \
  libayatana-appindicator3-dev \
  librsvg2-dev \
  gstreamer1.0-plugins-bad
```

### Run in Development Mode

```bash
git clone git@github.com:OriKuttner/yab.git
cd yab
npm install
npm run tauri dev
```

### Build `.deb` Package

```bash
npm run build:deb
```
This runs `./build-deb.sh` and outputs `yab.deb` ready for installation via `sudo dpkg -i yab.deb`.

#### Version Management & Bumping
The project's single source of truth for versioning is **`src-tauri/tauri.conf.json`**.

When `./build-deb.sh` is executed:
1. It reads the current version from `src-tauri/tauri.conf.json`.
2. Automatically increments the **PATCH** version (e.g. `0.2.0` → `0.2.1`).
3. Automatically synchronizes and overwrites the version across `package.json`, `src-tauri/Cargo.toml`, and the Debian `control` file.

> **Note on Changing Major/Minor Versions:**  
> Do not manually edit `package.json` or `Cargo.toml` (they will be overwritten on build). To bump a **MAJOR** or **MINOR** version (e.g., from `0.1.x` to `0.2.0`), update `"version": "0.2.0"` in **`src-tauri/tauri.conf.json`** using a valid three-part SemVer string. The next build will automatically propagate it.

---

## Connecting AI Agents via MCP

Once Vector Browser is running, its MCP server is automatically available at:

```
http://127.0.0.1:3567/sse
```

Any MCP-compatible client or AI orchestrator can connect to inspect pages, open tabs, fill forms, and navigate alongside you in real time. See [documentation/mcp-server.md](documentation/mcp-server.md) for the full protocol reference.

---

## Documentation

- [Architecture Overview](documentation/architecture.md)
- [MCP Server Specification](documentation/mcp-server.md)
- [User Guide](documentation/user-guide.md)
- [Installation & Build Guide](documentation/installation-and-build.md)

---

## Contributing & Multi-Platform Vision

Vector Browser is currently optimized for **Linux** leveraging native WebKitGTK bindings. However, our ultimate goal is to bring the dual-control AI browsing experience to **macOS** and **Windows**!

We warmly welcome community contributions! Specifically, we are looking for help with:
- **macOS Support:** Abstracting tab management and MCP bindings to use macOS `WKWebView`.
- **Windows Support:** Extending the backend to support `WebView2` via Tauri's cross-platform webview layer.
- **MCP Enhancements:** Expanding native tool capabilities for AI agent interactions.
- **UI & Accessibility:** Refining keyboard workflows and drawer animations.

If you are interested in contributing, feel free to fork the repository, open issues, or submit Pull Requests. Let's build the future of AI-native browsing together!

---

## MCP HTTP API (`curl`)

`yab` exposes its MCP server on `http://127.0.0.1:3567`.

- **Print built-in MCP help:**
  ```bash
  curl http://127.0.0.1:3567/mcp
  # or from the CLI:
  yab --help
  ```
- **List available tools (`tools/list`):**
  ```bash
  curl -X POST http://127.0.0.1:3567/mcp \
    -H "Content-Type: application/json" \
    -d '{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}'
  ```
- **Call a tool (`tools/call`):**
  ```bash
  curl -X POST http://127.0.0.1:3567/mcp \
    -H "Content-Type: application/json" \
    -d '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"browser_open_tab","arguments":{"url":"https://example.com"}}}'
  ```
- **Listen to real-time events (`GET /events` via SSE):**
  ```bash
  curl -N http://127.0.0.1:3567/events
  ```
  Emitted SSE events:
  - `window_opened`: `{"profile": "...", "title": "...", "url": "..."}`
  - `window_closed`: `{"profile": "..."}`
  - `title_changed`: `{"profile": "...", "title": "..."}`

---

## License

This project is licensed under the **GNU General Public License v3.0 (GPL-3.0)** — see the [LICENSE](LICENSE) file for details.
You are free to use, study, share, and modify this software under the terms of the GPLv3 license. See the [GNU GPL v3.0](https://www.gnu.org/licenses/gpl-3.0.en.html) for full details.

---

<div align="center">
  <sub>© 2026 Ori Kuttner — Built with Rust, WebKitGTK, and Angular.</sub>
</div>