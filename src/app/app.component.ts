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

  // True only when an actual loaded webpage is visible underneath the overlay
  hasActiveWebpage = computed(() => {
    const active = this.activeTab();
    return !!active && !!active.url && !this.tlsError();
  });

  // URL bar visibility logic:
  // If no active webpage (Start Screen / empty new tab / TLS error) -> ALWAYS visible!
  // Otherwise -> Visible on top hover, focus, or when tab drawer is open.
  isUrlBarVisible = computed(() => {
    if (!this.hasActiveWebpage()) {
      return true;
    }
    return (
      this.isHoveringTop() ||
      this.isInputFocused() ||
      this.isDrawerOpen()
    );
  });

  private autoHideTimeout: any = null;
  private readonly AUTO_HIDE_DELAY_MS = 5000;

  constructor() {
    this.initTauriListeners();
  }

  private async initTauriListeners() {
    try {
      const { listen } = await import("@tauri-apps/api/event");
      listen("hover-address-bar", () => this.handleNativeTopHover());
      listen("focus-address-bar", () => this.focusUrlInput());
      listen("overlay-unfocused", () => this.handleOverlayUnfocused());
      listen("open-tab-drawer", () => this.openDrawerFromShortcut());
      listen("new-tab-request", () => this.createTab());
      listen("clear-browsing-data-request", () => this.clearBrowsingData());
    } catch (e) {
      console.warn("Failed to register Tauri event listeners:", e);
    }
  }

  private clearAutoHideTimer() {
    if (this.autoHideTimeout) {
      clearTimeout(this.autoHideTimeout);
      this.autoHideTimeout = null;
    }
  }

  private scheduleAutoHide(delayMs: number = this.AUTO_HIDE_DELAY_MS) {
    this.clearAutoHideTimer();
    if (!this.hasActiveWebpage() || this.isDrawerOpen() || this.isInputFocused()) {
      return;
    }
    this.autoHideTimeout = setTimeout(() => {
      if (this.hasActiveWebpage() && !this.isDrawerOpen() && !this.isInputFocused()) {
        this.closeDrawerAndHide();
      }
    }, delayMs);
  }

  private handleNativeTopHover() {
    this.isHoveringTop.set(true);
    if (!this.isInputFocused()) {
      this.scheduleAutoHide(this.AUTO_HIDE_DELAY_MS);
    }
  }

  private handleOverlayUnfocused() {
    this.isInputFocused.set(false);
    const input = document.getElementById("url-input") as HTMLInputElement;
    if (input) input.blur();
    this.scheduleAutoHide(this.AUTO_HIDE_DELAY_MS);
  }

  private openDrawerFromShortcut() {
    this.clearAutoHideTimer();
    this.isDrawerOpen.set(true);
  }

  @HostListener("window:blur")
  handleWindowBlur() {
    if (this.hasActiveWebpage() && !this.isDrawerOpen()) {
      this.handleOverlayUnfocused();
    }
  }

  @HostListener("window:keydown", ["$event"])
  handleKeyboardShortcuts(event: KeyboardEvent) {
    // Ctrl+L or Cmd+L -> Focus and show URL bar
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "l") {
      event.preventDefault();
      this.focusUrlInput();
      return;
    }

    // Ctrl+\ or Cmd+\ -> Toggle Tab Drawer
    if ((event.ctrlKey || event.metaKey) && event.key === "\\") {
      event.preventDefault();
      this.toggleDrawer();
      return;
    }

    // Ctrl+T or Cmd+T -> Open new tab
    if ((event.ctrlKey || event.metaKey) && !event.shiftKey && event.key.toLowerCase() === "t") {
      event.preventDefault();
      this.createTab();
      return;
    }

    // Ctrl+Shift+R or Ctrl+F5 -> Hard Reload (Bypass Cache & Service Worker)
    if (
      ((event.ctrlKey || event.metaKey) && event.shiftKey && event.key.toLowerCase() === "r") ||
      ((event.ctrlKey || event.metaKey) && event.key === "F5")
    ) {
      event.preventDefault();
      this.reloadCurrentTab(true);
      return;
    }

    // Ctrl+R or F5 -> Normal Reload
    if (
      ((event.ctrlKey || event.metaKey) && !event.shiftKey && event.key.toLowerCase() === "r") ||
      (!event.ctrlKey && !event.metaKey && event.key === "F5")
    ) {
      event.preventDefault();
      this.reloadCurrentTab(false);
      return;
    }

    // Ctrl+Shift+Delete -> Clear Browsing Data
    if ((event.ctrlKey || event.metaKey) && event.shiftKey && event.key === "Delete") {
      event.preventDefault();
      this.clearBrowsingData();
      return;
    }

    // Escape -> Close floating bar/drawer if an active webpage exists underneath
    if (event.key === "Escape" && this.hasActiveWebpage()) {
      event.preventDefault();
      this.closeDrawerAndHide();
    }
  }

  async closeDrawerAndHide() {
    this.clearAutoHideTimer();
    this.isDrawerOpen.set(false);
    this.isInputFocused.set(false);
    this.isHoveringTop.set(false);
    const input = document.getElementById("url-input") as HTMLInputElement;
    if (input) input.blur();

    if (this.hasActiveWebpage()) {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke("hide_overlay");
      } catch (e) {}
    }
  }

  onTopHover(isHovering: boolean) {
    if (isHovering) {
      this.isHoveringTop.set(true);
      if (this.hasActiveWebpage() && !this.isDrawerOpen()) {
        import("@tauri-apps/api/core")
          .then(({ invoke }) => invoke("show_overlay", { mode: "url_bar" }))
          .catch(() => {});
        if (!this.isInputFocused() && !this.autoHideTimeout) {
          this.scheduleAutoHide(this.AUTO_HIDE_DELAY_MS);
        }
      }
    } else {
      if (this.hasActiveWebpage() && !this.isDrawerOpen() && !this.isInputFocused() && !this.autoHideTimeout) {
        this.scheduleAutoHide(this.AUTO_HIDE_DELAY_MS);
      }
    }
  }

  onInputFocus() {
    this.clearAutoHideTimer();
    this.isHoveringTop.set(true);
    this.isInputFocused.set(true);
    if (this.hasActiveWebpage() && !this.isDrawerOpen()) {
      import("@tauri-apps/api/core")
        .then(({ invoke }) => invoke("show_overlay", { mode: "url_bar_focus" }))
        .catch(() => {});
    }
  }

  onInputBlur() {
    this.isInputFocused.set(false);
    this.scheduleAutoHide(this.AUTO_HIDE_DELAY_MS);
  }

  onInputEscape() {
    this.closeDrawerAndHide();
  }

  async toggleDrawer() {
    const next = !this.isDrawerOpen();
    this.isDrawerOpen.set(next);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      if (next) {
        this.clearAutoHideTimer();
        await invoke("show_overlay", { mode: "drawer" });
      } else if (this.hasActiveWebpage()) {
        this.clearAutoHideTimer();
        this.isHoveringTop.set(false);
        this.isInputFocused.set(false);
        await invoke("hide_overlay");
      }
    } catch (e) {}
  }

  toggleAiMode() {
    this.isAiModeActive.update((active) => !active);
  }

  async focusUrlInput() {
    this.clearAutoHideTimer();
    this.isHoveringTop.set(true);
    this.isInputFocused.set(true);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const mode = this.hasActiveWebpage() && !this.isDrawerOpen() ? "url_bar_focus" : "full";
      await invoke("show_overlay", { mode });
    } catch (e) {}
    setTimeout(() => {
      const input = document.getElementById("url-input") as HTMLInputElement;
      if (input) {
        input.focus();
        input.select();
      }
    }, 40);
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
          await invoke("show_overlay", { mode: "full" });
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
    await this.closeDrawerAndHide();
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

  async backToSafety() {
    this.tlsError.set(null);
    this.showAdvancedTls.set(false);
    this.pendingUrl.set("");
    if (this.tabs().length === 0 || !this.activeTab()?.url) {
      this.urlInputValue.set("");
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke("show_overlay", { mode: "full" });
      } catch (e) {}
    } else {
      this.urlInputValue.set(this.activeTab()?.url || "");
      await this.closeDrawerAndHide();
    }
  }

  async createTab(url: string = "") {
    let finalId = "tab-" + Date.now();
    if (url) {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        const rustId = await invoke<string>("open_tab", { url });
        if (rustId) finalId = rustId;
      } catch (err) {
        console.error("Failed to open tab in Tauri:", err);
      }
    }

    const newTab: Tab = {
      id: finalId,
      title: url ? url : "New Tab",
      url: url,
      isLoading: !!url,
    };

    this.tabs.update((tabs) => [...tabs, newTab]);
    this.activeTabId.set(finalId);
    this.urlInputValue.set(url);

    if (url) {
      await this.closeDrawerAndHide();
    } else {
      this.isDrawerOpen.set(false);
      await this.focusUrlInput();
    }
  }

  async reloadCurrentTab(bypassCache: boolean = false) {
    const active = this.activeTab();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("reload_tab", { tabId: active?.id || null, bypassCache });
    } catch (err) {
      console.error("Failed to reload tab in Tauri:", err);
    }
  }

  async clearBrowsingData() {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("clear_browsing_data");
      // Trigger hard reload on active tab to refresh immediately
      if (this.activeTab()) {
        await this.reloadCurrentTab(true);
      }
    } catch (err) {
      console.error("Failed to clear browsing data:", err);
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
        this.activeTabId.set(lastTab.id);
        this.urlInputValue.set(lastTab.url);
        if (lastTab.url) {
          try {
            const { invoke } = await import("@tauri-apps/api/core");
            await invoke("switch_tab", { tabId: lastTab.id });
          } catch (err) {
            console.error("Failed to switch tab in Tauri:", err);
          }
        }
      } else {
        this.activeTabId.set(null);
        this.urlInputValue.set("");
        this.isDrawerOpen.set(false);
        try {
          const { invoke } = await import("@tauri-apps/api/core");
          await invoke("show_overlay", { mode: "full" });
        } catch (e) {}
      }
    }
  }

  async selectTab(tabId: string) {
    const tab = this.tabs().find((t) => t.id === tabId);
    if (tab) {
      this.activeTabId.set(tabId);
      this.urlInputValue.set(tab.url);
      if (tab.url) {
        try {
          const { invoke } = await import("@tauri-apps/api/core");
          await invoke("switch_tab", { tabId });
        } catch (err) {
          console.error("Failed to switch tab in Tauri:", err);
        }
        await this.closeDrawerAndHide();
      } else {
        this.isDrawerOpen.set(false);
        await this.focusUrlInput();
      }
    }
  }
}