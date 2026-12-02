# User & Navigation Guide

Vector Browser is built around a **Zero-Chrome UX** philosophy. Rather than consuming vertical screen real estate with permanent navigation toolbars, the browser grants 100% of the display area (`top: 0`) to the active web content, summoning tabs and address controls on-demand.

---

## The Floating Overlay

- **Invocation:** Hover your mouse near the top edge of the window, or press keyboard shortcuts (`F6` or `Ctrl+L`).
- **Dismissal:** Moving the mouse away or pressing `Escape` hides the overlay, returning full focus to the web page.
- **Dynamic Sizing:** The overlay dynamically scales up to 85% of available screen height (`window.screen.availHeight * 0.85`), with internal scrolling to prevent viewport overflow on smaller displays.

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl + T` | Open a new blank tab and focus address bar |
| `Ctrl + W` | Close the currently active tab |
| `Ctrl + Tab` | Switch to the next open tab |
| `Ctrl + Shift + Tab` | Switch to the previous open tab |
| `F6` or `Ctrl + L` | Focus address bar / toggle navigation overlay |
| `Ctrl + R` or `F5` | Reload the current tab |
| `Ctrl + Shift + R` or `Ctrl + F5` | Hard reload (bypass cache) |
| `Ctrl + Shift + Delete` | Open Clear Browsing Data dialog |
| `Escape` | Close overlay or cancel current action |

---

## Tab Management & Dual Control

- **Human Tabs:** Opened manually via UI or `Ctrl+T`. Display standard website titles and favicons.
- **Agent Tabs:** Opened by AI agents via MCP. These run in isolation with visual indicators denoting the agent owner (e.g. `agent_id`), preventing automated workflows from interfering with your active reading.
- **Co-Pilot Mode:** Agents can inspect or co-navigate an active human tab only when granted explicit permission.

---

## Privacy & Local Data Storage

- Cache and browsing state are preserved locally under:  
  `~/.local/share/yab/`
- Zero tracking: Vector Browser includes no telemetry, ad networks, or cloud profiling.
