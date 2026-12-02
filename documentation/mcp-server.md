# Model Context Protocol (MCP) Server

Vector Browser (YAB) features a native, embedded Model Context Protocol (MCP) server implemented directly in Rust (`axum`). It allows AI assistants and agents to interact with web sessions programmatically in real time.

---

## Connection Endpoints

The server listens locally on port **`3567`** using the standard MCP Server-Sent Events (SSE) transport:

- **SSE Stream:** `http://127.0.0.1:3567/sse`  
  Establishes the real-time event stream. Upon connection, the server yields an `endpoint` event containing the unique session URL:
  ```http
  event: endpoint
  data: /message?sessionId=<SESSION_ID>
  ```
- **JSON-RPC Message Endpoint:** `http://127.0.0.1:3567/message?sessionId=<SESSION_ID>`  
  Receives JSON-RPC 2.0 requests via `POST`.

---

## Supported Tools

### 1. `browser_open_tab`
Opens a new tab in the browser, switches focus to it, and updates the frontend overlay UI.

- **Parameters:**
  - `url` (*string*, required): Full URL to navigate to (e.g., `https://en.wikipedia.org`).
  - `agent_id` (*string*, optional): Identifier of the agent requesting the tab for session attribution.
- **Returns:**
  - Tab ID (e.g., `tab-1`) and confirmation text.

---

### 2. `browser_close_tab`
Closes a tab by its identifier and removes it from the browser UI and memory.

- **Parameters:**
  - `tab_id` (*string*, required): The ID of the tab to close.
- **Returns:**
  - Confirmation status.

---

### 3. `browser_get_page_content`
Extracts an interactive, token-optimized **Semantic Accessibility Tree** of the page currently loaded in the specified tab. Elements are tagged with short numerical reference IDs (`ref="e1"`, `ref="e2"`).

- **Parameters:**
  - `tab_id` (*string*, required): Target tab ID.
- **Returns:**
  - Plaintext semantic tree representation:
    ```text
    [heading level=1 ref="e1"] Linux [/heading]
    [paragraph ref="e2"] Linux is a family of open-source Unix-like operating systems... [/paragraph]
    [button ref="e3"] Download [/button]
    [link href="https://kernel.org" ref="e4"] The Linux Kernel Archives [/link]
    ```

---

### 4. `browser_interact`
Executes user interactions (clicks, keyboard input, scrolling) on specific elements identified by their semantic references.

- **Parameters:**
  - `tab_id` (*string*, required): Target tab ID.
  - `action` (*string*, required): One of:
    - `"click"`: Clicks the targeted element.
    - `"type"`: Enters text into an input or textarea element.
    - `"scroll"`: Scrolls the viewport.
  - `ref_id` (*string*, optional): Element reference ID from `browser_get_page_content` (required for click/type).
  - `value` (*string*, optional): Text to type (for `"type"`) or scroll direction (for `"scroll"`).
- **Returns:**
  - Result of interaction execution.

---

### 5. `browser_take_screenshot`
Captures an exact 1:1 hardware pixel snapshot of the rendered tab content via WebKitGTK and Cairo/GDK.

- **Parameters:**
  - `tab_id` (*string*, required): Target tab ID.
- **Returns:**
  - Standard MCP Image Content response:
    ```json
    {
      "content": [
        {
          "type": "image",
          "data": "iVBORw0KGgoAAAANSUhEUgA...",
          "mimeType": "image/png"
        }
      ],
      "isError": false
    }
    ```

---

## Integration Example (MCP Host / Client Configuration)

For general MCP hosts or tools like Claude Desktop or Vector Office Client:

```json
{
  "mcpServers": {
    "vector-browser": {
      "transport": "sse",
      "url": "http://127.0.0.1:3567/sse",
      "autoLaunch": {
        "command": "/usr/bin/vector-browser",
        "healthEndpoint": "http://127.0.0.1:3567/sse",
        "startupTimeoutMs": 2000
      }
    }
  }
}
```

## Manual Verification via cURL

To test the MCP server manually from terminal:

```bash
# 1. Connect to SSE stream
curl -N -s http://127.0.0.1:3567/sse

# 2. In another terminal, send initialize handshake
curl -X POST "http://127.0.0.1:3567/message?sessionId=<SESSION_ID>" \
  -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test-client","version":"1.0"}}}'

# 3. List available tools
curl -X POST "http://127.0.0.1:3567/message?sessionId=<SESSION_ID>" \
  -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}'
```
