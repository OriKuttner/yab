# Installation & Build Guide

This document describes how to compile Vector Browser from source, build standalone Debian packages (`.deb`), and configure runtime dependencies.

---

## Prerequisites (Debian / Ubuntu / Linux Mint)

Install required system development libraries:

```bash
sudo apt update
sudo apt install -y \
  build-essential \
  curl \
  wget \
  file \
  libssl-dev \
  libgtk-3-dev \
  libwebkit2gtk-4.1-dev \
  libcairo2-dev \
  libglib2.0-dev \
  libsoup-3.0-dev \
  javascriptcoregtk-4.1-dev
```

Ensure Node.js (v18+) and Rust (stable) are installed:

```bash
# Rust
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# Node.js (via NodeSource or NVM)
node -v
npm -v
```

---

## Building from Source

1. **Clone repository and install frontend dependencies:**
   ```bash
   git clone https://github.com/orikuttner/yab.git
   cd yab
   npm install
   ```

2. **Run in development mode:**
   ```bash
   npm run tauri dev
   ```

---

## Packaging Debian Package (`.deb`)

To produce an optimized release binary and a standalone `.deb` package:

```bash
# Build Angular frontend and Tauri deb bundle
npm run tauri build -- --bundles deb
```

Upon completion, the installer is generated at:
```
src-tauri/target/release/bundle/deb/vector-browser_0.1.0_amd64.deb
```

### Installing the Generated `.deb`

```bash
sudo dpkg -i src-tauri/target/release/bundle/deb/vector-browser_0.1.0_amd64.deb
sudo apt-get install -f # Fix any missing system dependencies if prompted
```

### Running Vector Browser

Once installed, launch it directly from your terminal or application launcher:

```bash
vector-browser
```

Or connect AI agents to its embedded MCP server at `http://127.0.0.1:3567/sse`.
