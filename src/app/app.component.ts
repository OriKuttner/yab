import { Component, HostListener, computed, signal } from "@angular/core";
import { CommonModule } from "@angular/common";
import { FormsModule } from "@angular/forms";

export interface Tab {
  id: string;
  title: string;
  url: string;
  favicon?: string;
  isLoading?: boolean;
}

export interface TlsCheckResult {
  is_valid: boolean;
  error_code: string;
  domain: string;
  certificate_subject: string;
  certificate_issuer: string;
  alt_names: string[];
  details: string;
}

@Component({
  selector: "app-root",
  standalone: true,
  imports: [CommonModule, FormsModule],
  templateUrl: "./app.component.html",
  styleUrl: "./app.component.css",
})
export class AppComponent {
  // Tabs state
  tabs = signal<Tab[]>([]);
  activeTabId = signal<string | null>(null);

  // UI state
  urlInputValue = signal<string>("");
  isDrawerOpen = signal<boolean>(false);
  isHoveringTop = signal<boolean>(false);
  isInputFocused = signal<boolean>(false);
  isAiModeActive = signal<boolean>(false);

  // TLS Interstitial state
  tlsError = signal<TlsCheckResult | null>(null);
  showAdvancedTls = signal<boolean>(false);
  pendingUrl = signal<string>("");

  // Active Tab computed
  activeTab = computed(() => {
    const currentId = this.activeTabId();
    return this.tabs().find((t) => t.id === currentId) || null;
  });

  // URL bar visibility logic:
  // If there are NO open tabs -> ALWAYS visible!
  // Otherwise -> Visible on top hover, focus, or when tab drawer is open.
  isUrlBarVisible = computed(() => {
    if (this.tabs().length === 0) {
      return true;
    }
    return (
      this.isHoveringTop() ||
      this.isInputFocused() ||
      this.isDrawerOpen()
    );
  });

  @HostListener("window:keydown", ["$event"])
  handleKeyboardShortcuts(event: KeyboardEvent) {
    // Ctrl+L or Cmd+L -> Focus and show URL bar
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "l") {
      event.preventDefault();
      this.focusUrlInput();
    }

    // Ctrl+\ or Cmd+\ -> Toggle Tab Drawer
    if ((event.ctrlKey || event.metaKey) && event.key === "\\") {
      event.preventDefault();
      this.toggleDrawer();
    }
  }

  onTopHover(isHovering: boolean) {
    this.isHoveringTop.set(isHovering);
  }

  onInputFocus() {
    this.isInputFocused.set(true);
  }

  onInputBlur() {
    this.isInputFocused.set(false);
  }

  toggleDrawer() {
    this.isDrawerOpen.update((open) => !open);
  }

  toggleAiMode() {
    this.isAiModeActive.update((active) => !active);
  }

  focusUrlInput() {
    this.isHoveringTop.set(true);
    setTimeout(() => {
      const input = document.getElementById("url-input") as HTMLInputElement;
      if (input) {
        input.focus();
        input.select();
      }
    }, 50);
  }

  async navigateToUrl(rawInput?: string) {
    let target = (rawInput ?? this.urlInputValue()).trim();
    if (!target) return;

    if (!target.startsWith("http://") && !target.startsWith("https://")) {
      if (target.includes(".") && !target.includes(" ")) {
        target = "https://" + target;
      } else {
        target = `https://duckduckgo.com/?q=${encodeURIComponent(target)}`;
      }
    }

    // TLS Pre-flight Check for HTTPS URLs
    if (target.startsWith("https://")) {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        const check = await invoke<TlsCheckResult>("check_tls_certificate", { url: target });
        if (!check.is_valid) {
          this.tlsError.set(check);
          this.pendingUrl.set(target);
          this.showAdvancedTls.set(false);
          this.urlInputValue.set(target);
          this.isInputFocused.set(false);
          return;
        }
      } catch (err) {
        console.warn("TLS pre-check failed or skipped:", err);
      }
    }

    this.tlsError.set(null);
    await this.executeNavigation(target);
  }

  async executeNavigation(target: string) {
    const currentActive = this.activeTab();
    if (!currentActive) {
      // Create a new tab if none exists
      await this.createTab(target);
    } else {
      // Update existing tab
      this.tabs.update((tabs) =>
        tabs.map((tab) =>
          tab.id === currentActive.id
            ? { ...tab, url: target, title: target, isLoading: true }
            : tab
        )
      );
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke("navigate_tab", { tabId: currentActive.id, url: target });
      } catch (err) {
        console.error("Failed to navigate tab in Tauri:", err);
      }
    }

    this.urlInputValue.set(target);
    this.isInputFocused.set(false);
    const input = document.getElementById("url-input") as HTMLInputElement;
    if (input) input.blur();
  }

  toggleAdvancedTls() {
    this.showAdvancedTls.update((v) => !v);
  }

  async proceedAnyway() {
    const err = this.tlsError();
    const target = this.pendingUrl();
    if (err && target) {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke("allow_insecure_host", { host: err.domain });
      } catch (e) {
        console.error("Failed to allow insecure host:", e);
      }
      this.tlsError.set(null);
      this.showAdvancedTls.set(false);
      await this.executeNavigation(target);
    }
  }

  backToSafety() {
    this.tlsError.set(null);
    this.showAdvancedTls.set(false);
    this.pendingUrl.set("");
    if (this.tabs().length === 0) {
      this.urlInputValue.set("");
    } else {
      this.urlInputValue.set(this.activeTab()?.url || "");
    }
  }

  async createTab(url: string = "") {
    const newId = "tab_" + Date.now();
    const newTab: Tab = {
      id: newId,
      title: url ? url : "New Tab",
      url: url,
      isLoading: !!url,
    };

    this.tabs.update((tabs) => [...tabs, newTab]);
    this.activeTabId.set(newId);
    this.urlInputValue.set(url);

    if (url) {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke("open_tab", { url });
      } catch (err) {
        console.error("Failed to open tab in Tauri:", err);
      }
    } else {
      this.focusUrlInput();
    }
  }

  async closeTab(tabId: string, event?: MouseEvent) {
    if (event) event.stopPropagation();

    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("close_tab", { tabId });
    } catch (err) {
      console.error("Failed to close tab in Tauri:", err);
    }

    const remaining = this.tabs().filter((t) => t.id !== tabId);
    this.tabs.set(remaining);

    if (this.activeTabId() === tabId) {
      if (remaining.length > 0) {
        const lastTab = remaining[remaining.length - 1];
        this.selectTab(lastTab.id);
      } else {
        this.activeTabId.set(null);
        this.urlInputValue.set("");
      }
    }
  }

  async selectTab(tabId: string) {
    const tab = this.tabs().find((t) => t.id === tabId);
    if (tab) {
      this.activeTabId.set(tabId);
      this.urlInputValue.set(tab.url);
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke("switch_tab", { tabId });
      } catch (err) {
        console.error("Failed to switch tab in Tauri:", err);
      }
    }
  }
}