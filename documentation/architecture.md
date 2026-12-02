# System Architecture

Vector Browser combines high-level reactive frontend controls with a low-level, high-performance Linux native runtime.

---

## Architectural Stack

```
+-------------------------------------------------------+
|                 Angular 19 Frontend                   |
|     (Tabs Overlay, Start Screen, About Modal)         |
+-------------------------------------------------------+
                           |
                     Tauri v2 IPC
                           |
+-------------------------------------------------------+
|                   Rust Backend (yab_lib)              |
|                                                       |
|  +---------------------+     +---------------------+  |
|  |     tabs.rs         |     |     mcp.rs          |  |
|  | (WebKitGTK Manager) |<--->|  (Native MCP Server)|  |
|  +---------------------+     +---------------------+  |
+-------------------------------------------------------+
       |                                   |
 WebKitGTK / Cairo               Axum SSE Server (Port 3567)
       |                                   |
  Linux X11/MATE                    AI Agents / MCP Hosts
```

---

## Core Components

### 1. Tauri v2 Backend (`src-tauri/`)
- Written in Rust using the latest Tauri v2 framework.
- Interacts directly with Linux GTK3 and `webkit2gtk-4.1`.
- Manages multi-tab lifecycles, window geometry, TLS verification, and native process bridges.

### 2. Native Multi-Threading MCP Runtime
- **Problem Solved:** On Linux GTK/X11, running an asynchronous Tokio runtime directly on GTK's main event loop can trigger event reactor conflicts or crashes (`there is no reactor running`).
- **Solution:** Vector Browser spawns its MCP Axum HTTP/SSE server within a **dedicated OS thread** operating its own independent multi-threaded Tokio runtime. Communication between the MCP server and WebKitGTK WebViews passes safely via thread-safe cross-thread dispatchers (`glib::idle_add_local`).

### 3. Pixel Capture Pipeline (`browser_take_screenshot`)
- Instead of relying on lossy DOM-to-Canvas text renders, Vector Browser hooks into the native Cairo rendering pipeline.
- It allocates a `cairo::ImageSurface` matching the WebKitGTK widget geometry, forces a widget draw into the Cairo context, and exports an uncompressed 8-bit RGBA PNG via `gdk::pixbuf_get_from_surface`.

### 4. Semantic Accessibility Extraction (`browser_get_page_content`)
- Employs an ultra-lean JavaScript extractor injected into the WebKit context.
- Traverses the live DOM to isolate interactive elements (headings, paragraphs, links, buttons, inputs).
- Annotates every interactive node with a lightweight reference token (`ref="eN"`), drastically reducing LLM token consumption while providing unambiguous target anchors for `browser_interact`.

### 5. Linux Environment Optimizations
- **DMA-BUF Compatibility:** To prevent hardware-accelerated freezes on certain Linux environments (such as MATE Desktop and X11), `WEBKIT_DISABLE_DMABUF_RENDERER=1` is enforced when initializing the WebKit context.
- **RTL & Scrollbar Direction:** Native scrollbar fixes ensure proper rendering across both LTR and RTL desktop locales (`he_IL.UTF-8`).
