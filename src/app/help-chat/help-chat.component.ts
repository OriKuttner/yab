import { ChangeDetectorRef, Component, OnInit, NgZone } from "@angular/core";
import { CommonModule } from "@angular/common";
import { FormsModule } from "@angular/forms";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface HelpContext {
  mode: string;
  url?: string | null;
  profile?: string | null;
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

@Component({
  selector: "app-help-chat",
  standalone: true,
  imports: [CommonModule, FormsModule],
  templateUrl: "./help-chat.component.html",
  styleUrls: ["./help-chat.component.css"],
})
export class HelpChatComponent implements OnInit {
  context: HelpContext = { mode: "tab", url: null, profile: null };
  config: DaphyConfig = {
    endpoint: "https://generativelanguage.googleapis.com/v1beta/openai/",
    model: "gemini-3.5-flash",
    api_key: "",
    system_prompt:
      "You are Daphy, a helpful AI assistant integrated into YAB browser.",
  };

  showConfigForm = true;
  awaitingSystemPrompt = false;
  userInput = "";
  isSending = false;
  messages: { sender: "user" | "daphy" | "info"; text: string }[] = [];
  yabHelpText = "";
  debugError = "";
  private apiMessages: ChatMessage[] = [];
  private mcpTools: any[] = [];

  constructor(private zone: NgZone, private cdr: ChangeDetectorRef) {}

  async ngOnInit(): Promise<void> {
    try {
      this.context = await invoke<HelpContext>("get_help_context");
    } catch (e) {
      this.debugError += `get_help_context error: ${e}\n`;
    }

    try {
      this.yabHelpText = await invoke<string>("get_yab_help_text");
    } catch (e) {
      this.debugError += `get_yab_help_text error: ${e}\n`;
    }

    try {
      const cfg = await invoke<DaphyConfig>("get_daphy_config");
      this.config = cfg;
      this.showConfigForm = !this.hasValidConfig(cfg);
    } catch (e) {
      this.debugError += `get_daphy_config error: ${e}\n`;
    }

    this.cdr.detectChanges();

    listen<HelpContext>("help-context-updated", (event) => {
      this.zone.run(() => {
        this.context = event.payload;
        this.cdr.detectChanges();
      });
    });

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

  async saveConfig(): Promise<void> {
    try {
      await invoke("save_daphy_config", { config: this.config });
      this.showConfigForm = false;
      this.messages.push({
        sender: "info",
        text: `Saved settings (${this.config.model}). You can now chat with Daphy.`,
      });
    } catch (e) {
      this.messages.push({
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
    if (!text || this.isSending) return;
    this.userInput = "";

    // Handle /k command
    if (text === "/k") {
      this.showConfigForm = true;
      return;
    }

    // Handle /s command
    if (text === "/s") {
      this.awaitingSystemPrompt = true;
      this.messages.push({
        sender: "info",
        text: `Current system prompt: "${this.config.system_prompt}". Enter the new system prompt:`,
      });
      return;
    }

    if (text.startsWith("/s ")) {
      const newPrompt = text.slice(3).trim();
      if (newPrompt) {
        await this.updateSystemPrompt(newPrompt);
      }
      return;
    }

    if (this.awaitingSystemPrompt) {
      this.awaitingSystemPrompt = false;
      await this.updateSystemPrompt(text);
      return;
    }

    this.messages.push({ sender: "user", text });
    this.isSending = true;

    try {
      if (this.apiMessages.length === 0) {
        this.apiMessages.push({
          role: "system",
          content: this.config.system_prompt,
        });
      }
      this.apiMessages.push({ role: "user", content: text });

      await this.runAgentLoop();
    } catch (e) {
      this.messages.push({ sender: "info", text: `Error: ${e}` });
    } finally {
      this.isSending = false;
    }
  }

  private async updateSystemPrompt(newPrompt: string): Promise<void> {
    this.config.system_prompt = newPrompt;
    await invoke("save_daphy_config", { config: this.config });
    if (this.apiMessages.length > 0 && this.apiMessages[0].role === "system") {
      this.apiMessages[0].content = newPrompt;
    }
    this.messages.push({
      sender: "info",
      text: "Daphy system prompt updated.",
    });
  }

  private async runAgentLoop(): Promise<void> {
    for (let step = 0; step < 6; step++) {
      const resp: any = await invoke("daphy_chat_completion", {
        messages: this.apiMessages,
        tools: this.mcpTools.length > 0 ? this.mcpTools : null,
      });

      const choice = resp?.choices?.[0]?.message;
      if (!choice) {
        this.messages.push({ sender: "info", text: "Empty response from model." });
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
          this.messages.push({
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
        this.messages.push({ sender: "daphy", text: choice.content });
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
      this.mcpTools = tools.map((t: any) => ({
        type: "function",
        function: {
          name: t.name,
          description: t.description,
          parameters: t.inputSchema,
        },
      }));
    } catch (e) {
      console.warn("Could not load MCP tools:", e);
    }
  }

  private async callMcpTool(name: string, args: any): Promise<string> {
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
