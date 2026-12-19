import { Component, ElementRef, HostListener, OnInit, ViewChild, signal } from "@angular/core";
import { CommonModule } from "@angular/common";
import { FormsModule } from "@angular/forms";
import { DomSanitizer, SafeHtml } from "@angular/platform-browser";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { marked } from "marked";

export interface HelpContext {
  mode: string;
  url?: string | null;
  profile?: string | null;
  tab_id?: string | null;
  version?: string;
}

export interface DaphyConfig {
  endpoint: string;
  model: string;
  api_key: string;
  system_prompt: string;
}

export interface ChatMessage {
  role: "user" | "assistant" | "system" | "tool";
  content: string;
  tool_call_id?: string;
  tool_calls?: any[];
}

export interface UiMessage {
  sender: "user" | "daphy" | "info";
  text: string;
}

@Component({
  selector: "app-help-chat",
  standalone: true,
  imports: [CommonModule, FormsModule],
  templateUrl: "./help-chat.component.html",
  styleUrls: ["./help-chat.component.css"],
})
export class HelpChatComponent implements OnInit {
  context = signal<HelpContext>({ mode: "tab", url: null, profile: null });
  config: DaphyConfig = {
    endpoint: "https://generativelanguage.googleapis.com/v1beta/openai/",
    model: "gemini-3.5-flash",
    api_key: "",
    system_prompt:
      "You are Daphy, a helpful AI assistant integrated into YAB browser.",
  };

  showConfigForm = signal(true);
  showSystemForm = signal(false);
  userInput = "";
  isSending = signal(false);
  messages = signal<UiMessage[]>([]);
  yabHelpText = signal("");
  debugError = signal("");
  fontSize = signal<number>(Number(localStorage.getItem("yab_daphy_font_size")) || 14);
  private apiMessages: ChatMessage[] = [];
  private mcpTools: any[] = [];

  @HostListener("window:keydown", ["$event"])
  onWindowKeydown(event: KeyboardEvent): void {
    if (!event.ctrlKey || event.altKey) return;
    if (event.key === "+" || event.key === "=") {
      event.preventDefault();
      this.setFontSize(this.fontSize() + 1);
    } else if (event.key === "-") {
      event.preventDefault();
      this.setFontSize(this.fontSize() - 1);
    } else if (event.key === "0") {
      event.preventDefault();
      this.setFontSize(14);
    }
  }

  private setFontSize(size: number): void {
    const clamped = Math.max(11, Math.min(24, size));
    this.fontSize.set(clamped);
    try {
      localStorage.setItem("yab_daphy_font_size", String(clamped));
    } catch {}
  }

  constructor(private sanitizer: DomSanitizer) {}

  renderMarkdown(text: string): SafeHtml {
    const html = marked.parse(text, { async: false, breaks: true }) as string;
    return this.sanitizer.bypassSecurityTrustHtml(html);
  }

  async ngOnInit(): Promise<void> {
    try {
      this.context.set(await invoke<HelpContext>("get_help_context"));
    } catch (e) {
      this.debugError.update((err) => `${err}get_help_context error: ${e}\n`);
    }

    try {
      this.yabHelpText.set(await invoke<string>("get_yab_help_text"));
    } catch (e) {
      this.debugError.update((err) => `${err}get_yab_help_text error: ${e}\n`);
    }

    try {
      const cfg = await invoke<DaphyConfig>("get_daphy_config");
      this.config = cfg;
      this.showConfigForm.set(!this.hasValidConfig(cfg));
    } catch (e) {
      this.debugError.update((err) => `${err}get_daphy_config error: ${e}\n`);
    }

    listen<HelpContext>("help-context-updated", (event) => {
      this.context.set(event.payload);
    });

    try {
      const savedUi = localStorage.getItem("yab_daphy_ui_messages");
      if (savedUi) {
        this.messages.set(JSON.parse(savedUi));
        this.scrollToBottom();
      }
      const savedApi = localStorage.getItem("yab_daphy_api_messages");
      if (savedApi) {
        this.apiMessages = JSON.parse(savedApi);
      }
    } catch (e) {
      console.warn("Failed to restore chat history:", e);
    }

    await this.loadMcpTools();
  }

  private hasValidConfig(cfg: DaphyConfig): boolean {
    const isLocal =
      cfg.endpoint.includes("localhost") || cfg.endpoint.includes("127.0.0.1");
    return (
      cfg.endpoint.trim().length > 0 &&
      cfg.model.trim().length > 0 &&
      (cfg.api_key.trim().length > 0 || isLocal)
    );
  }

  @ViewChild("scrollArea") scrollArea?: ElementRef<HTMLDivElement>;
  @ViewChild("chatInput") chatInput?: ElementRef<HTMLTextAreaElement>;

  private scrollToBottom(): void {
    setTimeout(() => {
      const el = this.scrollArea?.nativeElement;
      if (el) {
        el.scrollTop = el.scrollHeight;
      }
    }, 0);
  }

  private pushMessage(msg: UiMessage): void {
    this.messages.update((list) => {
      const next = [...list, msg];
      try {
        localStorage.setItem("yab_daphy_ui_messages", JSON.stringify(next));
        localStorage.setItem("yab_daphy_api_messages", JSON.stringify(this.apiMessages));
      } catch {}
      return next;
    });
    this.scrollToBottom();
  }

  async saveConfig(): Promise<void> {
    try {
      await invoke("save_daphy_config", { config: this.config });
      this.showConfigForm.set(false);
      this.pushMessage({
        sender: "info",
        text: `Saved settings (${this.config.model}). You can now chat with Daphy.`,
      });
    } catch (e) {
      this.pushMessage({
        sender: "info",
        text: `Failed to save settings: ${e}`,
      });
    }
  }

  onInputKeydown(event: KeyboardEvent): void {
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      this.sendMessage();
    }
  }

  autoResize(textarea: HTMLTextAreaElement): void {
    textarea.style.height = "auto";
    textarea.style.height = Math.min(textarea.scrollHeight, 140) + "px";
  }

  async sendMessage(): Promise<void> {
    const text = this.userInput.trim();
    if (!text || this.isSending()) return;
    this.userInput = "";

    if (text === "/reset") {
      this.messages.set([]);
      this.apiMessages = [];
      try {
        localStorage.removeItem("yab_daphy_ui_messages");
        localStorage.removeItem("yab_daphy_api_messages");
      } catch {}
      this.pushMessage({ sender: "info", text: "Chat history cleared." });
      return;
    }

    if (text === "/d") {
      const def = await invoke<string>("get_default_system_prompt");
      await this.updateSystemPrompt(def);
      return;
    }

    if (text === "/k") {
      this.showSystemForm.set(false);
      this.showConfigForm.set(true);
      return;
    }

    if (text === "/s") {
      this.showConfigForm.set(false);
      this.showSystemForm.set(true);
      return;
    }

    if (text.startsWith("/s ")) {
      const newPrompt = text.slice(3).trim();
      if (newPrompt) {
        await this.updateSystemPrompt(newPrompt);
      }
      return;
    }

    this.pushMessage({ sender: "user", text });
    this.isSending.set(true);
    this.scrollToBottom();

    try {
      const ctx = this.context();
      const helpCtxText =
        ctx.mode === "pwa"
          ? `[Current Active Window: mode=pwa, tab_id=${ctx.tab_id || ""}, url=${ctx.url || ""}, profile=${ctx.profile || "default"} (PWA mode: standalone app window without address bar or tabs)]`
          : `[Current Active Window: mode=tab (Tab mode: hover top edge or press Ctrl+L for address bar and Ctrl+T for tabs)]`;
      let resolvedSystem = this.config.system_prompt
        .replace(/\{\{time\}\}/g, new Date().toLocaleString())
        .replace(/\{\{helpcontext\}\}/g, helpCtxText);
      if (!this.config.system_prompt.includes("{{helpcontext}}")) {
        resolvedSystem += `\n\n${helpCtxText}`;
      }
      if (this.apiMessages.length === 0) {
        this.apiMessages.push({
          role: "system",
          content: resolvedSystem,
        });
      } else if (this.apiMessages[0].role === "system") {
        this.apiMessages[0].content = resolvedSystem;
      }
      this.apiMessages.push({ role: "user", content: text });

      await this.runAgentLoop();
    } catch (e) {
      this.pushMessage({ sender: "info", text: `Error: ${e}` });
    } finally {
      this.isSending.set(false);
      setTimeout(() => this.chatInput?.nativeElement?.focus(), 0);
    }
  }

  async saveSystemPrompt(): Promise<void> {
    try {
      await this.updateSystemPrompt(this.config.system_prompt);
      this.showSystemForm.set(false);
    } catch (e) {
      this.pushMessage({
        sender: "info",
        text: `Failed to save system prompt: ${e}`,
      });
    }
  }

  private async updateSystemPrompt(newPrompt: string): Promise<void> {
    this.config.system_prompt = newPrompt;
    await invoke("save_daphy_config", { config: this.config });
    if (this.apiMessages.length > 0 && this.apiMessages[0].role === "system") {
      this.apiMessages[0].content = newPrompt;
    }
    this.pushMessage({
      sender: "info",
      text: "Daphy system prompt updated.",
    });
  }

  private async runAgentLoop(): Promise<void> {
    for (let step = 0; step < 6; step++) {
      const historyToSend =
        this.apiMessages.length > 31
          ? [this.apiMessages[0], ...this.apiMessages.slice(1).slice(-30)]
          : this.apiMessages;
      const resp: any = await invoke("daphy_chat_completion", {
        messages: historyToSend,
        tools: this.mcpTools.length > 0 ? this.mcpTools : null,
      });

      const choice = resp?.choices?.[0]?.message;
      if (!choice) {
        this.pushMessage({ sender: "info", text: "Empty response from model." });
        return;
      }

      this.apiMessages.push({
        role: "assistant",
        content: choice.content || "",
        tool_calls: choice.tool_calls,
      });

      if (choice.tool_calls && choice.tool_calls.length > 0) {
        for (const tc of choice.tool_calls) {
          const fnName = tc.function?.name;
          let fnArgs: any = {};
          try {
            fnArgs = JSON.parse(tc.function?.arguments || "{}");
          } catch {}
          this.pushMessage({
            sender: "info",
            text: `Daphy is using ${fnName}...`,
          });
          const toolResult = await this.callMcpTool(fnName, fnArgs);
          this.apiMessages.push({
            role: "tool",
            tool_call_id: tc.id,
            content: toolResult,
          });
        }
        continue;
      }

      if (choice.content) {
        this.pushMessage({ sender: "daphy", text: choice.content });
      }
      return;
    }
  }

  private async loadMcpTools(): Promise<void> {
    try {
      const res = await fetch("http://127.0.0.1:3567/mcp", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list" }),
      });
      const data = await res.json();
      const tools = data?.result?.tools || [];
      this.mcpTools = [
        ...tools.map((t: any) => ({
          type: "function",
          function: {
            name: t.name,
            description: t.description,
            parameters: t.inputSchema,
          },
        })),
        {
          type: "function",
          function: {
            name: "yab_get_docs",
            description:
              "Get full documentation for YAB browser: CLI options, MCP server connection details, keyboard shortcuts, tab mode vs PWA mode, and Daphy slash commands.",
            parameters: { type: "object", properties: {} },
          },
        },
        {
          type: "function",
          function: {
            name: "daphy_get_memory",
            description:
              "Retrieve saved user details and preferences (e.g. name, email, phone, address, role) to help fill out forms or personalize responses.",
            parameters: { type: "object", properties: {} },
          },
        },
        {
          type: "function",
          function: {
            name: "daphy_save_memory",
            description:
              "Save or update a user detail or preference in local memory (e.g. name, email, phone, address, preferences). You may use this proactively whenever you learn useful information about the user that could help in future tasks or form filling, not only when explicitly asked.",
            parameters: {
              type: "object",
              properties: {
                key: { type: "string", description: "Memory key (e.g. full_name, email, phone, address)" },
                value: { type: "string", description: "Value to save (empty string to delete)" },
              },
              required: ["key", "value"],
            },
          },
        },
      ];
    } catch (e) {
      console.warn("Could not load MCP tools:", e);
    }
  }

  private async callMcpTool(name: string, args: any): Promise<string> {
    if (name === "daphy_get_memory") {
      return await invoke<string>("get_daphy_memory").catch((e) => `Error: ${e}`);
    }
    if (name === "daphy_save_memory") {
      return await invoke<string>("save_daphy_memory", {
        key: args?.key || "",
        value: args?.value ?? "",
      }).catch((e) => `Error: ${e}`);
    }
    if (name === "yab_get_docs") {
      const cliHelp = this.yabHelpText() || (await invoke<string>("get_yab_help_text").catch(() => ""));
      const ver = this.context().version || "unknown";
      return `Vector Browser (yab) v${ver}\nVector is an internal/proprietary AI agent management tool by Helicon (not open-source). Only Vector Browser (yab) and Vector IDE (vide) have been released as open-source and are publicly available on GitHub:\n- Vector Browser (yab): https://github.com/heliconbooks/yab\n- Vector IDE (vide): https://github.com/heliconbooks/vide\n\n${cliHelp}\n\nKeyboard Shortcuts:\n- F1: Open Help & Daphy chat\n- Ctrl+L / Alt+D: Focus address bar (tab mode)\n- Ctrl+T: New tab (tab mode)\n- Ctrl+W: Close tab\n- Ctrl+R / F5: Reload\n- Ctrl+Shift+R / Ctrl+F5: Hard reload\n- Ctrl+Shift+F5: Check for update and restart\n- F11: Fullscreen\n- F12 / Ctrl+Shift+I: DevTools\n\nModes:\n- tab mode: Full browser with top hover bar for address bar & tabs.\n- pwa mode: Standalone app window without address bar or tabs.\n\nDaphy Commands:\n- /s: Edit system prompt (supports {{time}} and {{helpcontext}})\n- /d: Reset system prompt to default\n- /k: Edit API endpoint, model, and key\n- /reset: Clear chat history`;
    }
    try {
      const res = await fetch("http://127.0.0.1:3567/mcp", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          jsonrpc: "2.0",
          id: Date.now(),
          method: "tools/call",
          params: { name, arguments: args },
        }),
      });
      const data = await res.json();
      const content = data?.result?.content;
      if (Array.isArray(content)) {
        return content
          .map((c: any) => (c.type === "text" ? c.text : `[${c.type}]`))
          .join("\n");
      }
      return JSON.stringify(data?.result ?? data);
    } catch (e) {
      return `Tool call error: ${e}`;
    }
  }
}
