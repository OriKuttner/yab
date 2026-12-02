# Vector Browser (YAB) Documentation

Welcome to the documentation for **Vector Browser** (internally known as **YAB** - *Yet Another Browser*).

Vector Browser is a lightweight, high-performance web browser designed for the modern AI era. Built on **Tauri v2**, **WebKitGTK**, and **Angular**, it bridges everyday human web browsing with autonomous AI agent interaction through native **Model Context Protocol (MCP)** support.

---

## Documentation Index

1. **[MCP Server Guide](mcp-server.md)**  
   Comprehensive specification of the built-in MCP server running at port `3567`, SSE transport, JSON-RPC 2.0 API, tool schemas (`browser_open_tab`, `browser_close_tab`, `browser_get_page_content`, `browser_interact`, `browser_take_screenshot`), and integration examples.

2. **[User & Navigation Guide](user-guide.md)**  
   Human navigation experience, keyboard shortcuts, zero-chrome overlay navigation, tab management, security, and session management.

3. **[Architecture & Design](architecture.md)**  
   System architecture, dual-control execution model, WebKitGTK and GTK3 integration, Linux optimizations (X11/MATE compatibility), Cairo pixel capture, and semantic tree DOM extraction.

4. **[Installation & Build Guide](installation-and-build.md)**  
   Building from source, packaging Debian (`.deb`) bundles, system prerequisites, and runtime configuration.

---

## Key Highlights

- **Native MCP Server (`http://127.0.0.1:3567/sse`):** Allows any MCP-compatible AI host (Vector Office, Claude Desktop, Cursor, Custom Agents) to navigate, read semantic page trees, interact, and capture screenshots.
- **Dual Control Model:** Humans browse via a clean Zero-Chrome UI while AI agents run dedicated background tabs or co-pilot on demand.
- **Ultra Lightweight & Fast:** Near-instant startup (<150ms) and minimal RAM footprint compared to Chromium-based alternatives.
- **Native Pixel Capture:** True 1:1 Cairo/GDK hardware-accelerated screenshot rendering.
