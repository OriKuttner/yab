import { ChangeDetectorRef, Component, HostListener, computed, signal } from "@angular/core";
import { CommonModule } from "@angular/common";
import { FormsModule } from "@angular/forms";
import { invoke } from "@tauri-apps/api/core";
import {
  BrowserSettings,
  DEFAULT_SETTINGS,
  SettingsModalComponent,
} from "./settings/settings-modal.component";
import {
  BookmarkFolder,
  BookmarkItem,
  BookmarksModalComponent,
} from "./bookmarks/bookmarks-modal.component";
import { CertInfo, CertModalComponent } from "./security/cert-modal.component";
import { HistoryEntry, HistoryModalComponent } from "./history/history-modal.component";
import {
  PermissionsModalComponent,
  SitePermissionEntry,
} from "./permissions/permissions-modal.component";
import { ProfilesModalComponent } from "./profiles/profiles-modal.component";
import { SiteSettingsModalComponent } from "./site-settings/site-settings-modal.component";
import { AboutModalComponent } from "./about/about-modal.component";
import { PwaModalComponent } from "./pwa/pwa-modal.component";
import { HelpChatComponent } from "./help-chat/help-chat.component";

export interface Tab {
  id: string;
  title: string;
  url: string;
  favicon?: string;
  isLoading?: boolean;
  canGoBack?: boolean;
  canGoForward?: boolean;
  isPlayingAudio?: boolean;
  isMuted?: boolean;
  profile?: string;
  isDiscarded?: boolean;
  scrollX?: number;
  scrollY?: number;
  lastActiveAt?: number;
  zoomPercent?: number;
  shortcutKey?: string;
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

export interface UrlSuggestion {
  url: string;
  title: string;
  host: string;
  favicon: string;
  source: "tab" | "history" | "search";
  tabId?: string;
}

export interface CredentialSummary {
  origin: string;
  username: string;
  backend: string;
}

export interface SaveCredentialPrompt {
  tabId: string;
  origin: string;
  host: string;
  username: string;
  password: string;
}

export interface AutofillPrompt {
  tabId: string;
  origin: string;
  host: string;
  accounts: CredentialSummary[];
}

export interface ClosedTabEntry {
  url: string;
  title: string;
}

export interface DownloadItem {
  id: string;
  filename: string;
  path: string;
  progress: number;
  status: "downloading" | "completed" | "failed";
  error?: string;
}

@Component({
  selector: "app-root",
  standalone: true,
  imports: [
    CommonModule,
    FormsModule,
    SettingsModalComponent,
    BookmarksModalComponent,
    CertModalComponent,
    HistoryModalComponent,
    PermissionsModalComponent,
    ProfilesModalComponent,
    AboutModalComponent,
    SiteSettingsModalComponent,
    PwaModalComponent,
    HelpChatComponent,
  ],
  templateUrl: "./app.component.html",
  styleUrl: "./app.component.css",
})
export class AppComponent {
  readonly isHelpWindow = window.location.search.includes("mode=help");
  // Tabs state
  tabs = signal<Tab[]>([]);
  private pendingScrollRestore = new Map<string, { x: number; y: number }>();
  private autoFreezeTimer = setInterval(() => this.checkAutoFreeze(), 60_000);
  activeTabId = signal<string | null>(null);
  draggedTabIndex = signal<number | null>(null);
  closedTabsStack = signal<ClosedTabEntry[]>([]);
  downloads = signal<DownloadItem[]>([]);

  // Settings & Session state
  settings = signal<BrowserSettings>({ ...DEFAULT_SETTINGS });
  isSettingsOpen = signal<boolean>(false);
  isSettingsWindow = new URLSearchParams(window.location.search).get("window") === "settings";
  isAboutOpen = signal<boolean>(false);
  isPwaModalOpen = signal<boolean>(false);
  private sessionSaveTimeout: any = null;

  // Bookmarks state
  isBookmarksOpen = signal<boolean>(false);
  bookmarkFolders = signal<BookmarkFolder[]>([]);
  bookmarksList = signal<BookmarkItem[]>([]);
  isCurrentUrlBookmarked = computed(() => {
    const tab = this.activeTab();
    if (!tab || !tab.url) return false;
    return this.bookmarksList().some((b) => b.url === tab.url);
  });
  toastMessage = signal<string | null>(null);
  private toastTimeout: any = null;

  // Security / Certificate modal state
  certModalInfo = signal<CertInfo | null>(null);
  bypassedInsecureHosts = signal<Set<string>>(new Set());
  securityState = computed<"https" | "http" | "insecure" | "none">(() => {
    const url = this.activeTab()?.url || "";
    if (!url) return "none";
    if (url.startsWith("http://")) return "http";
    if (url.startsWith("https://")) {
      try {
        const host = new URL(url).hostname.toLowerCase();
        if (this.bypassedInsecureHosts().has(host)) return "insecure";
      } catch (_e) {}
      return "https";
    }
    return "none";
  });

  // History modal state
  isHistoryOpen = signal<boolean>(false);
  historyEntries = signal<HistoryEntry[]>([]);

  // Site Permissions state
  permissionPrompt = signal<{ requestId: string; origin: string; permissionType: string } | null>(null);
  permissionRemember = signal<boolean>(true);
  sitePermissions = signal<SitePermissionEntry[]>([]);
  isPermissionsOpen = signal<boolean>(false);
  isSiteSettingsOpen = signal<boolean>(false);
  selectedProfile = signal<string>("default");
  isProfilesOpen = signal<boolean>(false);
  isAddingAddressProfile = signal<boolean>(false);
  newAddressProfileName = signal<string>("");

  // UI state
  urlInputValue = signal<string>("");
  isDrawerOpen = signal<boolean>(false);
  tabContextMenu = signal<{ tab: Tab; x: number; y: number } | null>(null);
  isHoveringTop = signal<boolean>(false);
  isInputFocused = signal<boolean>(false);
  isAiModeActive = signal<boolean>(false);
  isMenuOpen = signal<boolean>(false);
  isUpdateAvailable = signal<boolean>(false);
  isDownloadsOpen = signal<boolean>(false);
  zoomPercent = signal<number>(100);
  isZoomToastVisible = signal<boolean>(false);
  private zoomToastTimer: any = null;

  // Find in Page state
  isFindBarOpen = signal<boolean>(false);
  findQuery = signal<string>("");
  findMatchCount = signal<number | null>(null);

  // Omnibox Autocomplete state
  suggestions = signal<UrlSuggestion[]>([]);
  selectedSuggestionIndex = signal<number>(-1);
  private suggestionDebounceTimer: any = null;
  private suggestionRequestId = 0;
  private readonly SUGGESTION_DEBOUNCE_MS = 250;

  // Password Manager state
  savePrompt = signal<SaveCredentialPrompt | null>(null);
  autofillPrompt = signal<AutofillPrompt | null>(null);
  isSavingCredential = signal<boolean>(false);

  // Drawer Auto-close state
  private drawerAutoCloseTimer: any = null;
  private readonly DRAWER_AUTO_CLOSE_MS = 5000;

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

  hasPasswordPrompt = computed(() => {
    return !!this.savePrompt() || !!this.autofillPrompt();
  });

  hasFloatingPanel = computed(() => {
    return this.hasPasswordPrompt() || this.isFindBarOpen() || this.isMenuOpen();
  });

  // URL bar visibility logic:
  // If no active webpage (Start Screen / empty new tab / TLS error) -> ALWAYS visible!
  // Otherwise -> Visible on top hover, focus, menu open, or when tab drawer is open.
  isUrlBarVisible = computed(() => {
    if (!this.hasActiveWebpage()) {
      return true;
    }
    return (
      this.isHoveringTop() ||
      this.isInputFocused() ||
      this.isDrawerOpen() ||
      this.isMenuOpen()
    );
  });

  private autoHideTimeout: any = null;
  private readonly AUTO_HIDE_DELAY_MS = 5000;

  constructor(private cdr: ChangeDetectorRef) {
    this.initTauriListeners();
    this.initSettingsAndSession();
  }

  private async initTauriListeners() {
    try {
      const { listen } = await import("@tauri-apps/api/event");
      listen("hover-address-bar", () => this.handleNativeTopHover());
      listen("focus-address-bar", () => this.focusUrlInput());
      listen("overlay-unfocused", () => this.handleOverlayUnfocused());
      listen("open-tab-drawer", () => {
        if (!this.isDrawerOpen()) {
          this.toggleDrawer();
        }
      });
      listen("new-tab-with-drawer", () => this.createTabWithDrawer());
      listen("open-find-bar", () => this.openFindBar());
      listen("open-bookmarks", () => this.openBookmarks());
      listen("toggle-bookmark", () => this.toggleBookmarkCurrentTab());
      listen("open-settings", () => this.openSettings());
      listen("settings-updated", (event: any) => {
        if (event?.payload) {
          this.settings.set(event.payload);
          this.cdr.detectChanges();
        }
      });
      listen("open-history", () => this.openHistory());
      listen("escape-key-pressed", async () => {
        if (this.isFindBarOpen()) {
          this.closeFindBar();
        }
        await this.closeDrawerAndHide();
      });
      listen<{ requestId: string; origin: string; permissionType: string }>(
        "permission-request",
        async (event) => {
          this.permissionRemember.set(true);
          this.permissionPrompt.set(event.payload);
          this.cdr.detectChanges();
          try {
            const { invoke } = await import("@tauri-apps/api/core");
            await invoke("show_overlay_permission");
          } catch (_e) {}
        }
      );
      listen<{ tabId: string; isPlaying: boolean }>("tab-audio-changed", (event) => {
        const { tabId, isPlaying } = event.payload;
        this.tabs.update((list) =>
          list.map((t) => (t.id === tabId ? { ...t, isPlayingAudio: isPlaying } : t))
        );
        this.cdr.detectChanges();
      });
      listen("close-active-tab", () => {
        const currentId = this.activeTabId();
        if (currentId) {
          this.closeTab(currentId);
        }
      });
      listen("reopen-closed-tab", () => this.reopenClosedTab());
      listen<number>("cycle-tab", (event) => {
        if (typeof event.payload === "number") {
          this.cycleTab(event.payload);
        }
      });
      listen<number>("select-tab-index", (event) => {
        if (typeof event.payload === "number") {
          this.selectTabByIndex(event.payload);
        }
      });
      const namedTargetTabs = new Map<string, string>();
      listen<string | { url: string; target?: string; background?: boolean; profile?: string }>("open-url-in-new-tab", async (event) => {
        const payload = event.payload;
        const url = typeof payload === "string" ? payload.trim() : payload?.url?.trim() || "";
        const target = typeof payload === "string" ? "_blank" : payload?.target?.trim() || "_blank";
        const inBackground = typeof payload === "object" && payload ? !!payload.background : false;
        const profile = typeof payload === "object" && payload ? payload.profile?.trim() || undefined : undefined;
        if (!url) return;

        if (target.toLowerCase() !== "_blank" && !inBackground) {
          const existingTabId = namedTargetTabs.get(target);
          if (existingTabId && this.tabs().some((t) => t.id === existingTabId)) {
            await this.selectTab(existingTabId);
            try {
              const { invoke } = await import("@tauri-apps/api/core");
              await invoke("navigate_tab", { tabId: existingTabId, url });
            } catch (err) {
              console.error("Failed to navigate named target tab:", err);
            }
            return;
          }
          const newTabId = await this.createTab(url, false, profile, inBackground);
          namedTargetTabs.set(target, newTabId);
          return;
        }
        await this.createTab(url, false, profile, inBackground);
      });
      listen<{ id: string; filename: string; path: string }>("download-started", (event) => {
        const { id, filename, path } = event.payload || {};
        if (!id) return;
        this.downloads.update((list) => [
          { id, filename, path, progress: 0, status: "downloading" },
          ...list.slice(0, 19),
        ]);
      });
      listen<{ id: string; progress: number }>("download-progress", (event) => {
        const { id, progress } = event.payload || {};
        if (!id) return;
        this.downloads.update((list) =>
          list.map((d) => (d.id === id ? { ...d, progress: Math.round((progress || 0) * 100) } : d))
        );
      });
      listen<{ id: string; path: string }>("download-finished", (event) => {
        const { id, path } = event.payload || {};
        if (!id) return;
        this.downloads.update((list) =>
          list.map((d) => (d.id === id ? { ...d, progress: 100, status: "completed", path: path || d.path } : d))
        );
      });
      listen<{ id: string; error: string }>("download-failed", (event) => {
        const { id, error } = event.payload || {};
        if (!id) return;
        this.downloads.update((list) =>
          list.map((d) => (d.id === id ? { ...d, status: "failed", error } : d))
        );
      });
      listen<{ tabId: string; title: string }>("tab-title-changed", (event) => {
        const { tabId, title } = event.payload || {};
        if (tabId && title) {
          this.tabs.update((tabs) =>
            tabs.map((tab) => (tab.id === tabId ? { ...tab, title } : tab))
          );
        }
      });
      listen<{ tabId: string; url: string }>("tab-url-changed", (event) => {
        const { tabId, url } = event.payload || {};
        if (tabId && url) {
          this.tabs.update((tabs) =>
            tabs.map((tab) => (tab.id === tabId ? { ...tab, url } : tab))
          );
          if (this.activeTabId() === tabId && !this.isInputFocused()) {
            this.urlInputValue.set(url);
          }
          // Dismiss stale autofill banner if navigation left the prompt's origin
          const currentAutofill = this.autofillPrompt();
          if (currentAutofill && currentAutofill.tabId === tabId && !url.startsWith(currentAutofill.origin)) {
            this.autofillPrompt.set(null);
            this.maybeHideAfterPromptDismiss();
          }
        }
      });
      listen<{ tabId: string; canGoBack: boolean; canGoForward: boolean }>(
        "tab-nav-state-changed",
        (event) => {
          const { tabId, canGoBack, canGoForward } = event.payload || {};
          if (tabId) {
            this.tabs.update((tabs) =>
              tabs.map((tab) =>
                tab.id === tabId ? { ...tab, canGoBack, canGoForward } : tab
              )
            );
          }
        }
      );
      listen<any>("tab-zoom-changed", (event) => {
        const p = event.payload || {};
        const tabId = p.tabId || p.tab_id;
        const zoomPercent = p.zoomPercent ?? p.zoom_percent;
        if (typeof zoomPercent === "number" && tabId) {
          this.tabs.update((list) =>
            list.map((t) => (t.id === tabId ? { ...t, zoomPercent } : t))
          );
          if (tabId === this.activeTabId()) {
            this.zoomPercent.set(zoomPercent);
            this.showZoomToast();
          }
          this.scheduleSessionSave();
        }
      });
      listen<string>("tab-shortcut-pressed", (event) => {
        const letter = (event.payload || "").toUpperCase();
        if (!letter) return;
        const target = this.tabs().find((t) => t.shortcutKey === letter);
        if (target) {
          this.selectTab(target.id);
        }
      });
      listen<{ tabId: string; matchCount: number }>("find-matches-updated", (event) => {
        const { tabId, matchCount } = event.payload || {};
        if (tabId === this.activeTabId() && this.isFindBarOpen() && this.findQuery().length > 0) {
          this.findMatchCount.set(matchCount);
          this.cdr.detectChanges();
        }
      });
      listen<{ tabId: string; isLoading: boolean }>("tab-loading-changed", (event) => {
        const { tabId, isLoading } = event.payload || {};
        if (tabId && typeof isLoading === "boolean") {
          this.tabs.update((tabs) =>
            tabs.map((tab) => {
              if (tab.id !== tabId) return tab;
              if (isLoading && tab.title && tab.title !== tab.url) {
                return tab;
              }
              return { ...tab, isLoading };
            })
          );
          if (isLoading) {
            setTimeout(() => {
              this.tabs.update((tabs) =>
                tabs.map((tab) => (tab.id === tabId && tab.isLoading ? { ...tab, isLoading: false } : tab))
              );
            }, 10000);
          }
          if (!isLoading && this.pendingScrollRestore?.has(tabId)) {
            const pos = this.pendingScrollRestore.get(tabId)!;
            this.pendingScrollRestore.delete(tabId);
            import("@tauri-apps/api/core").then(({ invoke }) => {
              invoke("restore_tab_scroll", { tabId, scrollX: pos.x, scrollY: pos.y }).catch(() => {});
            });
          }
          this.cdr.detectChanges();
        }
      });

      // Clear stuck spinner if navigation finished or state was emitted
      listen<{ tabId: string; canGoBack: boolean; canGoForward: boolean }>("tab-nav-state", (event) => {
        const { tabId } = event.payload || {};
        if (tabId) {
          // If we receive navigation state and tab has a title, ensure loading isn't stuck indefinitely
          setTimeout(() => {
            this.tabs.update((tabs) =>
              tabs.map((tab) => (tab.id === tabId && tab.isLoading && tab.title && tab.title !== tab.url ? { ...tab, isLoading: false } : tab))
            );
            this.cdr.detectChanges();
          }, 1500);
        }
      });
      listen<{ tabId: string; favicon: string }>("tab-favicon-changed", (event) => {
        const { tabId, favicon } = event.payload || {};
        if (tabId && favicon) {
          this.tabs.update((tabs) =>
            tabs.map((tab) => (tab.id === tabId ? { ...tab, favicon } : tab))
          );
          this.cdr.detectChanges();
        }
      });
      invoke("sync_all_favicons").catch(() => {});
      listen<SaveCredentialPrompt>("prompt-save-credential", (event) => {
        if (event.payload && event.payload.username && event.payload.password) {
          this.clearAutoHideTimer();
          this.autofillPrompt.set(null);
          this.savePrompt.set(event.payload);
          this.cdr.detectChanges();
          this.syncOverlayDropdownHeight();
        }
      });
      listen<AutofillPrompt>("autofill-available", (event) => {
        if (
          event.payload &&
          Array.isArray(event.payload.accounts) &&
          event.payload.accounts.length > 0 &&
          !this.savePrompt()
        ) {
          this.clearAutoHideTimer();
          this.autofillPrompt.set(event.payload);
          this.cdr.detectChanges();
          this.syncOverlayDropdownHeight();
        }
      });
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
    if (
      !this.hasActiveWebpage() ||
      this.isDrawerOpen() ||
      this.isInputFocused() ||
      this.isSettingsOpen() ||
      this.isBookmarksOpen() ||
      !!this.certModalInfo() ||
      this.isHistoryOpen() ||
      !!this.permissionPrompt() ||
      this.isPermissionsOpen() ||
      this.isSiteSettingsOpen() ||
      this.isProfilesOpen() ||
      this.isAboutOpen() ||
      this.isPwaModalOpen()
    ) {
      return;
    }
    this.autoHideTimeout = setTimeout(() => {
      this.autoHideTimeout = null;
      if (
        this.hasActiveWebpage() &&
        !this.isDrawerOpen() &&
        !this.isInputFocused() &&
        !this.isSettingsOpen() &&
        !this.isBookmarksOpen() &&
        !this.certModalInfo() &&
        !this.isHistoryOpen() &&
        !this.permissionPrompt() &&
        !this.isPermissionsOpen() &&
        !this.isSiteSettingsOpen() &&
        !this.isProfilesOpen() &&
        !this.isAboutOpen() &&
        !this.isPwaModalOpen()
      ) {
        if (this.hasFloatingPanel()) {
          // Keep the overlay visible for the floating panel (e.g. Find bar),
          // but hide the URL bar itself and resize the overlay height after the CSS transition.
          this.isHoveringTop.set(false);
          this.cdr.detectChanges();
          setTimeout(() => this.syncOverlayDropdownHeight(), 220);
        } else {
          this.closeDrawerAndHide();
        }
      }
    }, delayMs);
  }

  private handleNativeTopHover() {
    this.isHoveringTop.set(true);
    if (!this.isInputFocused()) {
      this.scheduleAutoHide(this.AUTO_HIDE_DELAY_MS);
    }
    if (this.hasFloatingPanel()) {
      this.syncOverlayDropdownHeight();
    }
  }

  private handleOverlayUnfocused() {
    this.isInputFocused.set(false);
    this.isMenuOpen.set(false);
    this.clearSuggestions();
    const input = document.getElementById("url-input") as HTMLInputElement;
    if (input) input.blur();
    this.scheduleAutoHide(this.AUTO_HIDE_DELAY_MS);
  }

  private openDrawerFromShortcut() {
    this.clearAutoHideTimer();
    this.clearSuggestions();
    this.autofillPrompt.set(null);
    this.savePrompt.set(null);
    this.closeAllModals();
    this.isHoveringTop.set(true);
    this.isDrawerOpen.set(true);
    this.tabs.update((tabs) =>
      tabs.map((tab) => (tab.isLoading && tab.title && tab.title !== "New Tab" && tab.title !== tab.url ? { ...tab, isLoading: false } : tab))
    );
    this.cdr.detectChanges();
  }

  async onTopBarMouseMove(event: MouseEvent) {
    if (event.clientX <= 12 && event.clientY <= 12 && !this.isDrawerOpen()) {
      this.clearAutoHideTimer();
      this.autofillPrompt.set(null);
      this.savePrompt.set(null);
      this.closeAllModals();
      this.isHoveringTop.set(true);
      this.isDrawerOpen.set(true);
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke("show_overlay", { mode: "drawer" });
      } catch (e) {}
    }
  }

  @HostListener("window:blur")
  handleWindowBlur() {
    if (this.hasActiveWebpage() && !this.isDrawerOpen()) {
      this.handleOverlayUnfocused();
    }
  }

  @HostListener("window:keydown", ["$event"])
  handleKeyboardShortcuts(event: KeyboardEvent) {
    const ctrl = event.ctrlKey || event.metaKey;
    const shift = event.shiftKey;
    const alt = event.altKey;
    const code = event.code;

    // F11 -> Toggle Fullscreen
    if (!ctrl && !shift && !alt && code === "F11") {
      event.preventDefault();
      this.toggleFullscreen();
      return;
    }

    // Escape -> Exit Fullscreen (if active), Close Drawer or Address Bar
    if (!ctrl && !shift && !alt && (code === "Escape" || event.key === "Escape")) {
      let handled = false;
      try {
        invoke("exit_fullscreen_window");
      } catch (e) {}
      if (this.isFindBarOpen()) {
        this.closeFindBar();
        handled = true;
      }
      if (this.isDrawerOpen() || this.isInputFocused() || this.isHoveringTop()) {
        this.closeDrawerAndHide();
        handled = true;
      }
      if (handled) {
        event.preventDefault();
        return;
      }
    }

    // Alt+Left -> Back
    if (alt && !ctrl && !shift && code === "ArrowLeft") {
      event.preventDefault();
      this.goBack();
      return;
    }

    // Alt+Right -> Forward
    if (alt && !ctrl && !shift && code === "ArrowRight") {
      event.preventDefault();
      this.goForward();
      return;
    }

    // Ctrl+, -> Open Settings
    if (ctrl && !shift && !alt && code === "Comma") {
      event.preventDefault();
      this.openSettings();
      return;
    }

    // F12 or Ctrl+Shift+I -> Open Developer Tools
    if ((!ctrl && !shift && !alt && code === "F12") || (ctrl && shift && !alt && code === "KeyI")) {
      event.preventDefault();
      this.openDevTools();
      return;
    }

    // Ctrl+H -> Open History
    if (ctrl && !shift && !alt && code === "KeyH") {
      event.preventDefault();
      this.openHistory();
      return;
    }

    // Ctrl+Shift+B or Ctrl+Shift+O -> Open Bookmarks
    if (ctrl && shift && !alt && (code === "KeyB" || code === "KeyO")) {
      event.preventDefault();
      this.openBookmarks();
      return;
    }

    // Ctrl+D -> Quick Bookmark current page
    if (ctrl && !shift && !alt && code === "KeyD") {
      event.preventDefault();
      this.toggleBookmarkCurrentTab();
      return;
    }

    // Ctrl+F -> Find in Page
    if (ctrl && !shift && !alt && code === "KeyF") {
      event.preventDefault();
      this.openFindBar();
      return;
    }

    // Ctrl+P -> Print / Save as PDF
    if (ctrl && !shift && !alt && code === "KeyP") {
      event.preventDefault();
      this.printCurrentTab();
      return;
    }

    // Ctrl+W -> Close active tab
    if (ctrl && !shift && !alt && code === "KeyW") {
      event.preventDefault();
      const currentId = this.activeTabId();
      if (currentId) {
        this.closeTab(currentId);
      }
      return;
    }

    // Ctrl+Alt+T -> Reopen most recently closed tab
    if (ctrl && alt && !shift && code === "KeyT") {
      event.preventDefault();
      this.reopenClosedTab();
      return;
    }

    // Ctrl+Tab / Ctrl+Shift+Tab -> Cycle tabs
    if (ctrl && !alt && code === "Tab") {
      event.preventDefault();
      this.cycleTab(shift ? -1 : 1);
      return;
    }

    // Ctrl+1..9 -> Jump to tab by index
    if (ctrl && !shift && !alt && code.startsWith("Digit")) {
      const digit = parseInt(code.slice(5), 10);
      if (digit >= 1 && digit <= 9) {
        event.preventDefault();
        this.selectTabByIndex(digit);
        return;
      }
    }

    // Alt+Letter -> Jump to tab by custom shortcutKey
    if (alt && !ctrl && !shift && code.startsWith("Key")) {
      const letter = code.slice(3).toUpperCase();
      const target = this.tabs().find((t) => t.shortcutKey === letter);
      if (target) {
        event.preventDefault();
        this.selectTab(target.id);
        return;
      }
    }

    // Ctrl+Shift+T -> Open Tab Drawer, create a new tab, and focus address bar
    if (ctrl && shift && !alt && code === "KeyT") {
      event.preventDefault();
      this.createTabWithDrawer();
      return;
    }

    // Ctrl+T or Ctrl+\ or Ctrl+Shift+L or Alt+W -> Toggle Tab Drawer
    if (
      (ctrl && !shift && !alt && code === "KeyT") ||
      (ctrl && !alt && (code === "Backslash" || code === "IntlBackslash")) ||
      (ctrl && shift && !alt && code === "KeyL") ||
      (alt && !ctrl && !shift && code === "KeyW")
    ) {
      event.preventDefault();
      this.toggleDrawer();
      return;
    }

    // Ctrl+L or Alt+D or Alt+/ -> Focus and show URL bar
    if (
      (ctrl && !shift && !alt && code === "KeyL") ||
      (alt && !ctrl && !shift && (code === "KeyD" || code === "Slash"))
    ) {
      event.preventDefault();
      this.focusUrlInput();
      return;
    }

    // Ctrl++ / Ctrl+= / Ctrl+NumpadAdd -> Zoom In
    if (ctrl && !alt && (code === "Equal" || code === "NumpadAdd" || event.key === "+")) {
      event.preventDefault();
      this.zoomCurrentTab("in");
      return;
    }

    // Ctrl+- / Ctrl+NumpadSubtract -> Zoom Out
    if (ctrl && !alt && (code === "Minus" || code === "NumpadSubtract" || event.key === "-")) {
      event.preventDefault();
      this.zoomCurrentTab("out");
      return;
    }

    // Ctrl+0 / Ctrl+Numpad0 -> Reset Zoom
    if (ctrl && !shift && !alt && (code === "Digit0" || code === "Numpad0")) {
      event.preventDefault();
      this.zoomCurrentTab("reset");
      return;
    }

    // Ctrl+Shift+F5 -> Check for binary update and restart if updated
    if (ctrl && shift && !alt && code === "F5") {
      event.preventDefault();
      invoke("check_and_restart_if_updated_cmd");
      return;
    }

    // Ctrl+Shift+R or Ctrl+F5 -> Hard Reload (Bypass Cache & Service Worker)
    if (
      (ctrl && shift && !alt && code === "KeyR") ||
      (ctrl && !shift && !alt && code === "F5")
    ) {
      event.preventDefault();
      this.reloadCurrentTab(true);
      return;
    }

    // Ctrl+R or F5 -> Normal Reload
    if (
      (ctrl && !shift && !alt && code === "KeyR") ||
      (!ctrl && !alt && code === "F5")
    ) {
      event.preventDefault();
      this.reloadCurrentTab(false);
      return;
    }

    // Ctrl+Shift+Delete -> Clear Browsing Data
    if (ctrl && shift && code === "Delete") {
      event.preventDefault();
      this.clearBrowsingData();
      return;
    }

    // Escape -> Close menu, find bar, suggestions, password prompts, or floating bar/drawer
    if (code === "Escape") {
      if (this.isMenuOpen()) {
        event.preventDefault();
        this.closeMenu();
        return;
      }
      if (this.isFindBarOpen()) {
        event.preventDefault();
        this.closeFindBar();
        return;
      }
      if (this.hasActiveWebpage()) {
        event.preventDefault();
        if (this.suggestions().length > 0) {
          this.clearSuggestions();
          return;
        }
        if (this.hasPasswordPrompt()) {
          this.savePrompt.set(null);
          this.autofillPrompt.set(null);
          this.maybeHideAfterPromptDismiss();
          return;
        }
        this.closeDrawerAndHide();
      }
    }
  }

  private clearSuggestionTimer() {
    if (this.suggestionDebounceTimer) {
      clearTimeout(this.suggestionDebounceTimer);
      this.suggestionDebounceTimer = null;
    }
  }

  clearSuggestions() {
    this.clearSuggestionTimer();
    this.suggestionRequestId++;
    if (this.suggestions().length > 0 || this.selectedSuggestionIndex() !== -1) {
      this.suggestions.set([]);
      this.selectedSuggestionIndex.set(-1);
      this.syncOverlayDropdownHeight();
    }
  }

  onUrlInputChange(value: string) {
    this.urlInputValue.set(value);
    this.selectedSuggestionIndex.set(-1);
    this.clearSuggestionTimer();

    if (!this.isInputFocused()) {
      return;
    }

    const reqId = ++this.suggestionRequestId;
    this.suggestionDebounceTimer = setTimeout(() => {
      this.fetchUrlSuggestions(value, reqId);
    }, this.SUGGESTION_DEBOUNCE_MS);
  }

  private async fetchUrlSuggestions(rawQuery: string, requestId: number) {
    const trimmed = rawQuery.trim();
    const lower = trimmed.toLowerCase();

    // Find matching open tabs (excluding currently active tab)
    const openTabMatches: UrlSuggestion[] = [];
    if (lower.length > 0) {
      const activeId = this.activeTabId();
      for (const tab of this.tabs()) {
        if (tab.id === activeId || !tab.url) continue;
        if (
          tab.title.toLowerCase().includes(lower) ||
          tab.url.toLowerCase().includes(lower)
        ) {
          let host = tab.url;
          try {
            host = new URL(tab.url).host;
          } catch (_e) {}
          openTabMatches.push({
            url: tab.url,
            title: tab.title || host,
            host,
            favicon: tab.favicon || "",
            source: "tab",
            tabId: tab.id,
          });
          if (openTabMatches.length >= 2) break;
        }
      }
    }

    let backendMatches: UrlSuggestion[] = [];
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      // Rust searches SQLite history first and only falls back to DuckDuckGo if no local history matches
      backendMatches = await invoke<UrlSuggestion[]>("get_url_suggestions", {
        query: trimmed,
      });
    } catch (err) {
      console.warn("Failed to fetch URL suggestions:", err);
    }

    if (requestId !== this.suggestionRequestId || !this.isInputFocused()) {
      return;
    }

    // Deduplicate by URL, preferring open tab matches first
    const seenUrls = new Set<string>(openTabMatches.map((m) => m.url));
    const combined: UrlSuggestion[] = [...openTabMatches];
    for (const item of backendMatches) {
      if (!seenUrls.has(item.url)) {
        seenUrls.add(item.url);
        combined.push(item);
      }
      if (combined.length >= 7) break;
    }

    this.suggestions.set(combined);
    this.selectedSuggestionIndex.set(-1);
    this.cdr.detectChanges();
    this.syncOverlayDropdownHeight();
  }

  onUrlInputKeydown(event: KeyboardEvent) {
    const list = this.suggestions();
    if (event.key === "ArrowDown") {
      if (list.length > 0) {
        event.preventDefault();
        const next = (this.selectedSuggestionIndex() + 1) % list.length;
        this.selectedSuggestionIndex.set(next);
      }
      return;
    }

    if (event.key === "ArrowUp") {
      if (list.length > 0) {
        event.preventDefault();
        const curr = this.selectedSuggestionIndex();
        const next = curr <= 0 ? list.length - 1 : curr - 1;
        this.selectedSuggestionIndex.set(next);
      }
      return;
    }

    if (event.key === "Enter") {
      event.preventDefault();
      const idx = this.selectedSuggestionIndex();
      if (idx >= 0 && idx < list.length) {
        this.selectSuggestion(list[idx]);
      } else {
        this.clearSuggestions();
        this.navigateToUrl();
      }
      return;
    }

    if (event.key === "Escape") {
      event.preventDefault();
      if (list.length > 0) {
        this.clearSuggestions();
      } else {
        this.onInputEscape();
      }
    }
  }

  async selectSuggestion(item: UrlSuggestion) {
    this.clearSuggestions();
    if (item.source === "tab" && item.tabId) {
      await this.selectTab(item.tabId);
      return;
    }
    this.urlInputValue.set(item.url);
    await this.navigateToUrl(item.url);
  }

  private async syncOverlayDropdownHeight() {
    if (!this.hasActiveWebpage() || this.isDrawerOpen()) {
      return;
    }

    let height = 52;
    const list = this.suggestions();
    if (this.isMenuOpen()) {
      const screenHeight = typeof window !== 'undefined' ? (window.screen.availHeight || window.screen.height || 800) : 800;
      height = Math.round(screenHeight * 0.85);
    } else if (this.isInputFocused() && list.length > 0) {
      height = Math.min(440, 56 + list.length * 50 + 20);
    } else if (this.isFindBarOpen()) {
      height = this.isUrlBarVisible() ? 124 : 84;
    } else if (this.savePrompt()) {
      height = this.isUrlBarVisible() ? 240 : 200;
    } else if (this.autofillPrompt()) {
      const count = Math.min(3, this.autofillPrompt()!.accounts.length);
      const base = this.isUrlBarVisible() ? 150 : 115;
      height = Math.min(310, base + count * 44);
    }

    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("set_overlay_height", { height });
    } catch (_e) {}
  }

  private async maybeHideAfterPromptDismiss() {
    if (
      this.hasActiveWebpage() &&
      !this.isDrawerOpen() &&
      !this.isInputFocused() &&
      !this.isHoveringTop() &&
      !this.hasFloatingPanel()
    ) {
      await this.closeDrawerAndHide();
    } else {
      await this.syncOverlayDropdownHeight();
      if (!this.isInputFocused() && !this.hasFloatingPanel()) {
        this.scheduleAutoHide(this.AUTO_HIDE_DELAY_MS);
      }
    }
  }

  // --- Browser Menu (Right-Side Top Bar) ---
  async toggleMenu() {
    const next = !this.isMenuOpen();
    if (next) {
      this.clearAutoHideTimer();
      this.clearSuggestions();
      this.isHoveringTop.set(true);
      this.isMenuOpen.set(true);
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        const updated = await invoke<boolean>("is_binary_updated_cmd");
        this.isUpdateAvailable.set(updated);
        if (this.hasActiveWebpage() && !this.isDrawerOpen()) {
          await invoke("show_overlay", { mode: "url_bar_focus" });
        }
      } catch (_e) {}
      await this.syncOverlayDropdownHeight();
    } else {
      await this.closeMenu();
    }
  }

  async restartForUpdate() {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("check_and_restart_if_updated_cmd");
    } catch (_e) {}
  }

  async closeMenu() {
    if (!this.isMenuOpen()) return;
    this.isMenuOpen.set(false);
    await this.maybeHideAfterPromptDismiss();
  }

  // --- Find in Page (Ctrl+F) ---
  async openFindBar() {
    if (!this.hasActiveWebpage()) return;
    this.clearAutoHideTimer();
    this.clearSuggestions();
    this.isMenuOpen.set(false);
    this.isFindBarOpen.set(true);
    if (this.isHoveringTop() && !this.isInputFocused()) {
      this.scheduleAutoHide(this.AUTO_HIDE_DELAY_MS);
    }
    this.cdr.detectChanges();

    try {
      const { invoke } = await import("@tauri-apps/api/core");
      if (!this.isDrawerOpen()) {
        await invoke("show_overlay", { mode: "url_bar_focus" });
      }
    } catch (_e) {}
    await this.syncOverlayDropdownHeight();

    setTimeout(() => {
      const input = document.getElementById("find-input") as HTMLInputElement;
      if (input) {
        input.focus();
        input.select();
      }
      if (this.findQuery().trim()) {
        this.onFindQueryChange(this.findQuery());
      }
    }, 40);
  }

  async onFindQueryChange(value: string) {
    this.findQuery.set(value);
    const active = this.activeTab();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      if (!value) {
        this.findMatchCount.set(null);
        await invoke("clear_find_in_page", { tabId: active?.id || null });
      } else {
        await invoke("find_in_page", { tabId: active?.id || null, query: value });
      }
    } catch (err) {
      console.error("Failed to search in page:", err);
    }
  }

  async findNextMatch() {
    if (!this.findQuery()) return;
    const active = this.activeTab();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("find_next", { tabId: active?.id || null });
    } catch (_e) {}
  }

  async findPreviousMatch() {
    if (!this.findQuery()) return;
    const active = this.activeTab();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("find_previous", { tabId: active?.id || null });
    } catch (_e) {}
  }

  onFindKeydown(event: KeyboardEvent) {
    if (event.key === "Enter") {
      event.preventDefault();
      if (event.shiftKey) {
        this.findPreviousMatch();
      } else {
        this.findNextMatch();
      }
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      this.closeFindBar();
    }
  }

  async closeFindBar() {
    const active = this.activeTab();
    this.isFindBarOpen.set(false);
    this.findMatchCount.set(null);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("clear_find_in_page", { tabId: active?.id || null });
    } catch (_e) {}
    await this.maybeHideAfterPromptDismiss();
  }

  // --- Navigation, Print & Fullscreen ---
  async goBack() {
    const active = this.activeTab();
    if (!active?.canGoBack) return;
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("go_back", { tabId: active.id });
    } catch (err) {
      console.error("Failed to navigate back:", err);
    }
  }

  async goForward() {
    const active = this.activeTab();
    if (!active?.canGoForward) return;
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("go_forward", { tabId: active.id });
    } catch (err) {
      console.error("Failed to navigate forward:", err);
    }
  }

  async printCurrentTab() {
    if (!this.hasActiveWebpage()) return;
    this.isMenuOpen.set(false);
    const active = this.activeTab();
    await this.closeDrawerAndHide();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("print_tab", { tabId: active?.id || null });
    } catch (err) {
      console.error("Failed to print tab:", err);
    }
  }

  async toggleFullscreen() {
    this.isMenuOpen.set(false);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("toggle_fullscreen_window");
    } catch (err) {
      console.error("Failed to toggle fullscreen:", err);
    }
  }

  async cycleTab(delta: number) {
    const list = this.tabs();
    if (list.length <= 1) return;
    const currentId = this.activeTabId();
    const idx = list.findIndex((t) => t.id === currentId);
    const base = idx === -1 ? 0 : idx;
    const nextIdx = (base + delta + list.length) % list.length;
    await this.selectTab(list[nextIdx].id);
  }

  async selectTabByIndex(index: number) {
    const list = this.tabs();
    if (list.length === 0) return;
    // Ctrl+9 (index 9) selects the last tab like Chrome
    const targetIdx = index === 9 ? list.length - 1 : index;
    if (targetIdx >= 0 && targetIdx < list.length) {
      await this.selectTab(list[targetIdx].id);
    }
  }

  async reopenClosedTab() {
    const stack = this.closedTabsStack();
    if (stack.length === 0) return;
    const lastClosed = stack[stack.length - 1];
    this.closedTabsStack.set(stack.slice(0, -1));
    this.isMenuOpen.set(false);
    await this.createTab(lastClosed.url);
  }

  async confirmSaveCredential() {
    const prompt = this.savePrompt();
    if (!prompt || this.isSavingCredential()) return;

    this.isSavingCredential.set(true);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke<string>("save_credential", {
        origin: prompt.origin,
        username: prompt.username,
        password: prompt.password,
      });
    } catch (err) {
      console.error("Failed to save credential:", err);
    } finally {
      this.isSavingCredential.set(false);
      this.savePrompt.set(null);
      await this.maybeHideAfterPromptDismiss();
    }
  }

  async dismissSaveCredential() {
    this.savePrompt.set(null);
    await this.maybeHideAfterPromptDismiss();
  }

  async applyAutofill(username: string) {
    const prompt = this.autofillPrompt();
    if (!prompt) return;

    this.autofillPrompt.set(null);
    this.isHoveringTop.set(false);
    this.isInputFocused.set(false);
    this.clearAutoHideTimer();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("autofill_credential", {
        tabId: prompt.tabId,
        username,
      });
    } catch (err) {
      console.error("Failed to autofill credential:", err);
      await this.maybeHideAfterPromptDismiss();
    }
  }

  async dismissAutofill() {
    this.autofillPrompt.set(null);
    await this.maybeHideAfterPromptDismiss();
  }

  async closeDrawerAndHide() {
    this.clearDrawerAutoCloseTimer();
    this.clearAutoHideTimer();
    this.clearSuggestions();
    this.isMenuOpen.set(false);
    this.isDrawerOpen.set(false);
    this.isInputFocused.set(false);
    this.isHoveringTop.set(false);
    const input = document.getElementById("url-input") as HTMLInputElement;
    if (input) input.blur();

    if (this.hasActiveWebpage() && !this.hasFloatingPanel()) {
      // Allow WebKitGTK to flush the updated transparent DOM before hiding the X11 overlay surface
      await new Promise<void>((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(() => resolve()))
      );
      if (
        this.hasActiveWebpage() &&
        !this.isDrawerOpen() &&
        !this.isInputFocused() &&
        !this.isHoveringTop() &&
        !this.hasFloatingPanel() &&
        !this.isSettingsOpen() &&
        !this.isBookmarksOpen() &&
        !this.certModalInfo() &&
        !this.isHistoryOpen() &&
        !this.permissionPrompt() &&
        !this.isPermissionsOpen() &&
        !this.isSiteSettingsOpen() &&
        !this.isProfilesOpen() &&
        !this.isAboutOpen() &&
        !this.isPwaModalOpen()
      ) {
        try {
          const { invoke } = await import("@tauri-apps/api/core");
          await invoke("hide_overlay");
        } catch (e) {}
      }
    } else if (this.hasFloatingPanel()) {
      await this.syncOverlayDropdownHeight();
    }
  }

  onTopHover(isHovering: boolean) {
    if (isHovering) {
      this.isHoveringTop.set(true);
      if (this.hasFloatingPanel()) {
        this.syncOverlayDropdownHeight();
      }
      if (
        this.hasActiveWebpage() &&
        !this.isDrawerOpen() &&
        !this.isInputFocused() &&
        !this.autoHideTimeout
      ) {
        this.scheduleAutoHide(this.AUTO_HIDE_DELAY_MS);
      }
    } else {
      if (
        this.hasActiveWebpage() &&
        !this.isDrawerOpen() &&
        !this.isInputFocused() &&
        !this.autoHideTimeout
      ) {
        this.scheduleAutoHide(this.AUTO_HIDE_DELAY_MS);
      }
    }
  }

  onInputFocus() {
    this.clearAutoHideTimer();
    this.isMenuOpen.set(false);
    this.isHoveringTop.set(true);
    this.isInputFocused.set(true);
    if (this.hasActiveWebpage() && !this.isDrawerOpen()) {
      import("@tauri-apps/api/core")
        .then(({ invoke }) => invoke("show_overlay", { mode: "url_bar_focus" }))
        .catch(() => {});
    }
    // Show recent local history immediately when focusing an empty address bar
    if (!this.urlInputValue().trim()) {
      const reqId = ++this.suggestionRequestId;
      this.fetchUrlSuggestions("", reqId);
    }
  }

  onInputBlur() {
    this.isInputFocused.set(false);
    this.clearSuggestions();
    this.scheduleAutoHide(this.AUTO_HIDE_DELAY_MS);
  }

  onInputEscape() {
    this.closeDrawerAndHide();
  }

  async toggleDrawer() {
    const next = !this.isDrawerOpen();
    if (next) {
      this.closeAllModals();
      this.autofillPrompt.set(null);
      this.savePrompt.set(null);
      this.startDrawerAutoCloseTimer();
    } else {
      this.clearDrawerAutoCloseTimer();
    }
    this.isDrawerOpen.set(next);
    this.isMenuOpen.set(false);
    this.clearSuggestions();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      if (next) {
        this.clearAutoHideTimer();
        await invoke("show_overlay", { mode: "drawer" });
      } else if (this.hasActiveWebpage() && !this.hasFloatingPanel()) {
        this.clearAutoHideTimer();
        this.isHoveringTop.set(false);
        this.isInputFocused.set(false);
        await invoke("hide_overlay");
      } else if (this.hasFloatingPanel()) {
        await invoke("show_overlay", { mode: "url_bar" });
        await this.syncOverlayDropdownHeight();
      }
    } catch (e) {}
  }

  onDrawerMouseEnter() {
    this.clearDrawerAutoCloseTimer();
  }

  onDrawerMouseLeave() {
    if (this.isDrawerOpen()) {
      this.startDrawerAutoCloseTimer();
    }
  }

  private startDrawerAutoCloseTimer() {
    this.clearDrawerAutoCloseTimer();
    this.drawerAutoCloseTimer = setTimeout(() => {
      if (this.isDrawerOpen()) {
        this.closeDrawerAndHide();
      }
    }, this.DRAWER_AUTO_CLOSE_MS);
  }

  private clearDrawerAutoCloseTimer() {
    if (this.drawerAutoCloseTimer) {
      clearTimeout(this.drawerAutoCloseTimer);
      this.drawerAutoCloseTimer = null;
    }
  }

  toggleAiMode() {
    this.isAiModeActive.update((active) => !active);
  }

  async focusUrlInput() {
    this.clearAutoHideTimer();
    this.isMenuOpen.set(false);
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
    this.clearSuggestions();
    this.isMenuOpen.set(false);
    let target = (rawInput ?? this.urlInputValue()).trim();
    if (!target) return;

    if (!target.startsWith("http://") && !target.startsWith("https://")) {
      // localhost, *.localhost, IPv4 or [IPv6] hosts with optional port/path default to http://
      const localHostPattern = /^(localhost|[\w-]+\.localhost|\d{1,3}(\.\d{1,3}){3}|\[[0-9a-fA-F:]+\])(:\d+)?([/?#].*)?$/i;
      if (/^(file|about):/i.test(target)) {
        // Keep explicit file:// and about: URLs as they are
      } else if (localHostPattern.test(target)) {
        target = "http://" + target;
      } else if (target.includes(".") && !target.includes(" ")) {
        target = "https://" + target;
      } else {
        target = this.getSearchUrl(target);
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
    this.autofillPrompt.set(null);
    this.isFindBarOpen.set(false);
    this.findMatchCount.set(null);
    const currentActive = this.activeTab();
    if (!currentActive) {
      // Create a new tab if none exists
      await this.createTab(target);
    } else if ((currentActive.profile || "default") !== (this.selectedProfile() || "default")) {
      // Open in a new tab with the newly selected profile
      await this.createTab(target, false, this.selectedProfile() || "default");
    } else {
      // Update existing tab
      this.tabs.update((tabs) =>
        tabs.map((tab) =>
          tab.id === currentActive.id
            ? { ...tab, url: target, title: target, favicon: undefined, isLoading: true }
            : tab
        )
      );
      this.cdr.detectChanges();
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke("navigate_tab", { tabId: currentActive.id, url: target });
      } catch (err) {
        console.error("Failed to navigate tab in Tauri:", err);
      }
    }

    this.urlInputValue.set(target);
    this.scheduleSessionSave();
    await this.closeDrawerAndHide();
  }

  onAddressProfileSelectChange(value: string, selectEl?: HTMLSelectElement) {
    if (value === "__add_new__") {
      if (selectEl) {
        selectEl.value = this.selectedProfile();
      }
      this.newAddressProfileName.set("");
      this.isAddingAddressProfile.set(true);
      return;
    }
    this.selectedProfile.set(value);
  }

  confirmAddAddressProfile() {
    const clean = this.newAddressProfileName()
      .trim()
      .toLowerCase()
      .replace(/[^a-z0-9_-]/g, "");
    if (clean) {
      if (!this.settings().profiles.includes(clean)) {
        this.updateSetting("profiles", [...this.settings().profiles, clean]);
      }
      this.selectedProfile.set(clean);
    }
    this.isAddingAddressProfile.set(false);
    this.newAddressProfileName.set("");
  }

  cancelAddAddressProfile() {
    this.isAddingAddressProfile.set(false);
    this.newAddressProfileName.set("");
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

  async createTabWithDrawer() {
    this.isMenuOpen.set(false);
    await this.createTab("", true);
  }

  openTabContextMenu(tab: Tab, event: MouseEvent) {
    event.preventDefault();
    event.stopPropagation();
    const x = Math.min(event.clientX, window.innerWidth - 200);
    const y = Math.min(event.clientY, window.innerHeight - 220);
    this.tabContextMenu.set({ tab, x, y });
  }

  closeTabContextMenu() {
    this.tabContextMenu.set(null);
  }

  async duplicateTabInProfile(tab: Tab, profile: string) {
    this.closeTabContextMenu();
    await this.createTab(tab.url, false, profile, false, tab.id);
  }

  async createTab(url: string = "", forceOpenDrawer: boolean = false, profile?: string, inBackground: boolean = false, insertAfterTabId?: string) {
    if (!inBackground) {
      this.autofillPrompt.set(null);
      this.isFindBarOpen.set(false);
      this.findMatchCount.set(null);
      this.isMenuOpen.set(false);
      this.zoomPercent.set(100);
    }
    const finalId = "tab-" + Date.now() + "-" + Math.floor(Math.random() * 1000);
    const tabProfile = profile || this.selectedProfile() || "default";
    const newTab: Tab = {
      id: finalId,
      title: url ? url : "New Tab",
      url: url,
      isLoading: !!url,
      canGoBack: false,
      canGoForward: false,
      profile: tabProfile,
    };

    // Register tab before invoking open_tab so fast load/title events always match this tabId
    this.tabs.update((tabs) => {
      if (insertAfterTabId) {
        const idx = tabs.findIndex((t) => t.id === insertAfterTabId);
        if (idx !== -1) {
          const next = [...tabs];
          next.splice(idx + 1, 0, newTab);
          return next;
        }
      }
      return [...tabs, newTab];
    });
    if (!inBackground) {
      this.activeTabId.set(finalId);
      this.urlInputValue.set(url);
    }
    this.cdr.detectChanges();

    if (url) {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke<string>("open_tab", { url, tabId: finalId, profile: tabProfile, background: inBackground });
      } catch (err) {
        console.error("Failed to open tab in Tauri:", err);
      }
      if (!inBackground) {
        await this.closeDrawerAndHide();
      } else {
        this.showToast("Opening in new background tab");
      }
    } else {
      this.isDrawerOpen.set(!!forceOpenDrawer);
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke("show_overlay", { mode: "full" });
      } catch (err) {}
      await this.focusUrlInput();
    }
    return finalId;
  }

  async openDownloadedFile(path: string) {
    await this.closeDownloadsManager();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("open_downloaded_file", { path });
    } catch (err) {
      console.error("Failed to open downloaded file:", err);
    }
  }

  async showDownloadInFolder(path: string) {
    await this.closeDownloadsManager();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("show_in_folder", { path });
    } catch (err) {
      console.error("Failed to show download in folder:", err);
    }
  }

  dismissDownload(id: string) {
    this.downloads.update((list) => list.filter((d) => d.id !== id));
  }

  async openDownloadsManager() {
    this.isMenuOpen.set(false);
    this.isDownloadsOpen.set(true);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("show_overlay", { mode: "full" });
    } catch {}
  }

  async closeDownloadsManager() {
    this.isDownloadsOpen.set(false);
    await this.closeDrawerAndHide();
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

  async zoomCurrentTab(action: "in" | "out" | "reset") {
    const active = this.activeTab();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("zoom_tab", { tabId: active?.id || null, action });
    } catch (err) {
      console.error("Failed to zoom tab in Tauri:", err);
    }
  }

  showZoomToast() {
    this.isZoomToastVisible.set(true);
    if (this.zoomToastTimer) {
      clearTimeout(this.zoomToastTimer);
    }
    this.zoomToastTimer = setTimeout(() => {
      this.isZoomToastVisible.set(false);
      this.zoomToastTimer = null;
    }, 1500);
  }

  setActiveTabShortcut(key: string) {
    const active = this.activeTab();
    if (!active) return;
    const normalized = (key || "").trim().toUpperCase();
    this.tabs.update((list) => {
      const updated = list.map((t) => {
        if (t.id === active.id) {
          return { ...t, shortcutKey: normalized || undefined };
        }
        // Ensure uniqueness: clear this shortcut from any other tab
        if (normalized && t.shortcutKey === normalized) {
          return { ...t, shortcutKey: undefined };
        }
        return t;
      });
      try {
        const map: Record<string, string> = {};
        for (const t of updated) {
          if (t.shortcutKey) {
            map[t.id] = t.shortcutKey;
          }
        }
        localStorage.setItem("yab_tab_shortcuts", JSON.stringify(map));
      } catch (_e) {}
      return updated;
    });
  }

  async clearBrowsingData() {
    this.isMenuOpen.set(false);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("clear_browsing_data");
      this.clearSuggestions();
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

    const closingTab = this.tabs().find((t) => t.id === tabId);
    if (closingTab && closingTab.url) {
      this.closedTabsStack.update((stack) => {
        const next = [...stack, { url: closingTab.url, title: closingTab.title || closingTab.url }];
        return next.slice(-20);
      });
    }

    if (this.autofillPrompt()?.tabId === tabId) {
      this.autofillPrompt.set(null);
    }
    if (this.activeTabId() === tabId && this.isFindBarOpen()) {
      this.isFindBarOpen.set(false);
      this.findMatchCount.set(null);
    }

    if (!closingTab?.isDiscarded) {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke("close_tab", { tabId });
      } catch (err) {
        console.error("Failed to close tab in Tauri:", err);
      }
    }

    const remaining = this.tabs().filter((t) => t.id !== tabId);
    this.tabs.set(remaining);

    if (this.activeTabId() === tabId) {
      if (remaining.length > 0) {
        const lastTab = remaining[remaining.length - 1];
        this.activeTabId.set(lastTab.id);
        this.zoomPercent.set(lastTab.zoomPercent ?? 100);
        this.urlInputValue.set(lastTab.url);
        if (lastTab.url) {
          try {
            const { invoke } = await import("@tauri-apps/api/core");
            if (lastTab.isDiscarded) {
              this.tabs.update((list) =>
                list.map((t) => (t.id === lastTab.id ? { ...t, isDiscarded: false, isLoading: true } : t))
              );
              await invoke<string>("open_tab", {
                url: lastTab.url,
                tabId: lastTab.id,
                profile: lastTab.profile || "default",
              });
            } else {
              await invoke("switch_tab", { tabId: lastTab.id });
            }
          } catch (err) {
            console.error("Failed to switch tab in Tauri:", err);
          }
        }
      } else {
        this.activeTabId.set(null);
        this.zoomPercent.set(100);
        this.urlInputValue.set("");
        this.isDrawerOpen.set(false);
        this.isMenuOpen.set(false);
        try {
          const { invoke } = await import("@tauri-apps/api/core");
          await invoke("show_overlay", { mode: "full" });
        } catch (e) {}
      }
    }
    this.scheduleSessionSave();
  }

  closeAllModals() {
    this.isSettingsOpen.set(false);
    this.isAboutOpen.set(false);
    this.isPwaModalOpen.set(false);
    this.isBookmarksOpen.set(false);
    this.isHistoryOpen.set(false);
    this.isPermissionsOpen.set(false);
    this.isSiteSettingsOpen.set(false);
    this.isProfilesOpen.set(false);
    this.isDownloadsOpen.set(false);
    this.isMenuOpen.set(false);
    this.isDrawerOpen.set(false);
    this.cdr.detectChanges();
  }

  async selectTab(tabId: string) {
    this.closeAllModals();
    this.autofillPrompt.set(null);
    if (this.isFindBarOpen()) {
      await this.closeFindBar();
    }
    const now = Date.now();
    const prevActiveId = this.activeTabId();
    this.tabs.update((list) =>
      list.map((t) =>
        t.id === tabId || t.id === prevActiveId ? { ...t, lastActiveAt: now } : t
      )
    );
    const tab = this.tabs().find((t) => t.id === tabId);
    if (tab) {
      this.activeTabId.set(tabId);
      this.zoomPercent.set(tab.zoomPercent ?? 100);
      this.urlInputValue.set(tab.url);
      this.selectedProfile.set(tab.profile || "default");
      if (tab.url) {
        try {
          const { invoke } = await import("@tauri-apps/api/core");
          if (tab.isDiscarded) {
            if (tab.scrollX || tab.scrollY) {
              this.pendingScrollRestore.set(tabId, {
                x: tab.scrollX || 0,
                y: tab.scrollY || 0,
              });
            }
            this.tabs.update((list) =>
              list.map((t) => (t.id === tabId ? { ...t, isDiscarded: false, isLoading: true } : t))
            );
            await invoke<string>("open_tab", {
              url: tab.url,
              tabId: tab.id,
              profile: tab.profile || "default",
            });
            if (tab.zoomPercent && tab.zoomPercent !== 100) {
              await invoke("set_tab_zoom", {
                tabId: tab.id,
                zoomPercent: tab.zoomPercent,
              });
            }
          } else {
            await invoke("switch_tab", { tabId });
          }
          if (!this.isDrawerOpen()) {
            await invoke("show_overlay", { mode: "bar" });
          }
        } catch (err) {
          console.error("Failed to switch tab in Tauri:", err);
        }
      } else {
        this.isDrawerOpen.set(false);
        try {
          const { invoke } = await import("@tauri-apps/api/core");
          await invoke("show_overlay", { mode: "full" });
        } catch (e) {}
        await this.focusUrlInput();
      }
      this.scheduleSessionSave();
    }
  }

  async freezeTab(tabId: string, event?: Event): Promise<void> {
    if (event) {
      event.stopPropagation();
    }
    const list = this.tabs();
    const index = list.findIndex((t) => t.id === tabId);
    if (index <= 0) return; // Never freeze the first tab
    const tab = list[index];
    if (!tab || tab.isDiscarded || !tab.url) return;

    const wasActive = this.activeTabId() === tabId;
    let scrollX = tab.scrollX || 0;
    let scrollY = tab.scrollY || 0;

    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const pos = await invoke<[number, number]>("freeze_tab", { tabId });
      if (Array.isArray(pos) && pos.length >= 2) {
        scrollX = pos[0];
        scrollY = pos[1];
      }
    } catch (err) {
      console.error("Failed to freeze tab in Tauri:", err);
    }

    this.tabs.update((tabs) =>
      tabs.map((t) =>
        t.id === tabId
          ? { ...t, isDiscarded: true, isLoading: false, scrollX, scrollY }
          : t
      )
    );

    if (wasActive && list[0]) {
      await this.selectTab(list[0].id);
    } else {
      this.scheduleSessionSave();
    }
  }

  private checkAutoFreeze(): void {
    const minutes = this.settings()?.tab_freeze_minutes ?? 30;
    if (minutes <= 0) return;
    const now = Date.now();
    const thresholdMs = minutes * 60 * 1000;
    const activeId = this.activeTabId();
    const list = this.tabs();
    for (let i = 1; i < list.length; i++) {
      const tab = list[i];
      if (
        tab.id !== activeId &&
        !tab.isDiscarded &&
        tab.url &&
        now - (tab.lastActiveAt ?? now) >= thresholdMs
      ) {
        void this.freezeTab(tab.id);
      }
    }
  }

  // --- Tab Drag & Drop Reordering ---
  onTabDragStart(index: number, event: DragEvent) {
    this.draggedTabIndex.set(index);
    if (event.dataTransfer) {
      event.dataTransfer.effectAllowed = "move";
      event.dataTransfer.setData("text/plain", String(index));
    }
  }

  onTabDragOver(index: number, event: DragEvent) {
    event.preventDefault();
    if (event.dataTransfer) {
      event.dataTransfer.dropEffect = "move";
    }
  }

  onTabDragEnd() {
    this.draggedTabIndex.set(null);
  }

  onTabDrop(targetIndex: number, event: DragEvent) {
    event.preventDefault();
    const sourceIndex = this.draggedTabIndex();
    if (sourceIndex === null || sourceIndex === targetIndex) {
      this.draggedTabIndex.set(null);
      return;
    }

    const currentTabs = [...this.tabs()];
    const [movedTab] = currentTabs.splice(sourceIndex, 1);
    currentTabs.splice(targetIndex, 0, movedTab);
    this.tabs.set(currentTabs);
    this.draggedTabIndex.set(null);
    this.scheduleSessionSave();
  }

  // --- Settings & Session Restore ---
  private async initSettingsAndSession() {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const loaded = await invoke<BrowserSettings>("get_settings");
      if (loaded) {
        this.settings.set({ ...DEFAULT_SETTINGS, ...loaded });
      }
      await this.loadBookmarks();

      if (this.settings().restore_session) {
        const sessionTabs = await invoke<
          Array<{ tab_id: string; url: string; title: string; favicon: string; is_active: boolean; profile?: string; zoom_percent?: number }>
        >("load_session");
        if (sessionTabs && sessionTabs.length > 0 && this.tabs().length === 0) {
          const validTabs = sessionTabs.filter((st) => !!st.url);
          if (validTabs.length > 0) {
            const activeTab = validTabs.find((st) => st.is_active) || validTabs[validTabs.length - 1];
            let savedShortcuts: Record<string, string> = {};
            try {
              const raw = localStorage.getItem("yab_tab_shortcuts");
              if (raw) savedShortcuts = JSON.parse(raw);
            } catch (_e) {}
            const restoredTabs: Tab[] = validTabs.map((st, idx) => {
              const id = st.tab_id || `tab-${Date.now()}-${idx}`;
              return {
                id,
                title: st.title || st.url,
                url: st.url,
                favicon: st.favicon || "",
                isLoading: false,
                profile: st.profile || "default",
                isDiscarded: true,
                zoomPercent: st.zoom_percent || 100,
                shortcutKey: savedShortcuts[id] || undefined,
              };
            });
            this.tabs.set(restoredTabs);
            const targetId = activeTab.tab_id || restoredTabs[restoredTabs.length - 1].id;
            await this.selectTab(targetId);
            try {
              const { invoke } = await import("@tauri-apps/api/core");
              await invoke("show_overlay", { mode: "bar" });
            } catch (e) {}
            return;
          }
        }
      }
    } catch (e) {
      console.warn("Failed to load settings or restore session:", e);
    }
  }

  scheduleSessionSave() {
    if (this.sessionSaveTimeout) {
      clearTimeout(this.sessionSaveTimeout);
    }
    this.sessionSaveTimeout = setTimeout(async () => {
      this.sessionSaveTimeout = null;
      const currentTabs = this.tabs();
      const activeId = this.activeTabId();
      const payload = currentTabs
        .filter((t) => !!t.url)
        .map((t) => ({
          tab_id: t.id,
          url: t.url,
          title: t.title || "",
          favicon: t.favicon || "",
          is_active: t.id === activeId,
          profile: t.profile || "default",
          zoom_percent: t.zoomPercent || 100,
        }));
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke("save_session", { tabs: payload });
      } catch (_e) {}
    }, 800);
  }

  private getSearchUrl(query: string): string {
    const q = encodeURIComponent(query);
    const s = this.settings();
    switch (s.search_engine) {
      case "google":
        return `https://www.google.com/search?q=${q}`;
      case "startpage":
        return `https://www.startpage.com/do/search?q=${q}`;
      case "kagi":
        return `https://kagi.com/search?q=${q}`;
      case "custom":
        if (s.custom_search_url && s.custom_search_url.includes("%s")) {
          return s.custom_search_url.replace("%s", q);
        }
        return `https://duckduckgo.com/?q=${q}`;
      case "duckduckgo":
      default:
        return `https://duckduckgo.com/?q=${q}`;
    }
  }

  async openPwaModal() {
    this.clearAutoHideTimer();
    this.isMenuOpen.set(false);
    this.isDrawerOpen.set(false);
    this.isPwaModalOpen.set(true);
    this.cdr.detectChanges();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("show_overlay", { mode: "full" });
    } catch (_e) {}
  }

  async closePwaModal() {
    this.isPwaModalOpen.set(false);
    this.cdr.detectChanges();
    await this.closeDrawerAndHide();
  }

  async openSettings() {
    this.clearAutoHideTimer();
    this.isMenuOpen.set(false);
    this.isDrawerOpen.set(false);
    await this.closeDrawerAndHide();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("open_settings_window");
    } catch (_e) {}
  }

  async closeSettings() {
    if (this.isSettingsWindow) {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke("close_settings_window");
      } catch (_e) {}
      return;
    }
    this.isSettingsOpen.set(false);
    this.cdr.detectChanges();
    await new Promise((resolve) => requestAnimationFrame(() => resolve(null)));
    await this.closeDrawerAndHide();
  }

  async updateSetting<K extends keyof BrowserSettings>(key: K, value: BrowserSettings[K]) {
    const updated = { ...this.settings(), [key]: value };
    this.settings.set(updated);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("save_settings", { settings: updated });
      const { emit } = await import("@tauri-apps/api/event");
      await emit("settings-updated", updated);
    } catch (e) {
      console.error("Failed to save settings:", e);
    }
  }

  // --- Bookmarks ---
  async loadBookmarks() {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const data = await invoke<{ folders: BookmarkFolder[]; bookmarks: BookmarkItem[] }>(
        "get_bookmarks"
      );
      if (data) {
        this.bookmarkFolders.set(data.folders);
        this.bookmarksList.set(data.bookmarks);
        this.cdr.detectChanges();
      }
    } catch (e) {
      console.warn("Failed to load bookmarks:", e);
    }
  }

  async openBookmarks() {
    this.clearAutoHideTimer();
    this.isMenuOpen.set(false);
    this.isDrawerOpen.set(false);
    await this.loadBookmarks();
    this.isBookmarksOpen.set(true);
    this.cdr.detectChanges();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("show_overlay", { mode: "full" });
    } catch (_e) {}
  }

  async closeBookmarks() {
    this.isBookmarksOpen.set(false);
    this.cdr.detectChanges();
    await this.closeDrawerAndHide();
  }

  async toggleBookmarkCurrentTab() {
    const tab = this.activeTab();
    if (!tab || !tab.url) return;
    const existing = this.bookmarksList().find((b) => b.url === tab.url);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      if (existing) {
        await invoke("delete_bookmark_by_url", { url: tab.url });
        this.showToast("Bookmark removed");
      } else {
        await invoke("add_bookmark", {
          title: tab.title || tab.url,
          url: tab.url,
          favicon: tab.favicon || "",
          folderId: null,
        });
        this.showToast(`Bookmarked: ${tab.title || tab.url}`);
      }
      await this.loadBookmarks();
    } catch (e) {
      console.error("Failed to toggle bookmark:", e);
    }
  }

  async showToast(message: string, durationMs: number = 2500) {
    if (this.toastTimeout) {
      clearTimeout(this.toastTimeout);
    }
    this.toastMessage.set(message);
    this.cdr.detectChanges();

    const overlayWasHidden =
      this.hasActiveWebpage() &&
      !this.isUrlBarVisible() &&
      !this.hasFloatingPanel() &&
      !this.isSettingsOpen() &&
      !this.isSiteSettingsOpen() &&
      !this.isBookmarksOpen() &&
      !this.isPwaModalOpen();

    if (overlayWasHidden) {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke("show_overlay", { mode: "url_bar_focus" });
        await invoke("set_overlay_height", { height: 110 });
      } catch (_e) {}
    }

    this.toastTimeout = setTimeout(async () => {
      this.toastMessage.set(null);
      this.toastTimeout = null;
      this.cdr.detectChanges();
      if (
        this.hasActiveWebpage() &&
        !this.isUrlBarVisible() &&
        !this.hasFloatingPanel() &&
        !this.isSettingsOpen() &&
        !this.isSiteSettingsOpen() &&
        !this.isBookmarksOpen() &&
        !this.isPwaModalOpen()
      ) {
        await this.closeDrawerAndHide();
      }
    }, durationMs);
  }

  async openBookmarkUrl(url: string, newTab: boolean) {
    this.isBookmarksOpen.set(false);
    this.cdr.detectChanges();
    if (newTab || !this.activeTab()) {
      await this.createTab(url);
      await this.closeDrawerAndHide();
    } else {
      await this.executeNavigation(url);
    }
  }

  async deleteBookmark(id: number) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("delete_bookmark", { id });
      await this.loadBookmarks();
    } catch (e) {
      console.error("Failed to delete bookmark:", e);
    }
  }

  async moveBookmark(id: number, folderId: number | null) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("move_bookmark", { id, folderId });
      await this.loadBookmarks();
    } catch (e) {
      console.error("Failed to move bookmark:", e);
    }
  }

  async createBookmarkFolder(name: string) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("create_bookmark_folder", { name });
      await this.loadBookmarks();
    } catch (e) {
      console.error("Failed to create bookmark folder:", e);
    }
  }

  async deleteBookmarkFolder(id: number) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("delete_bookmark_folder", { id });
      await this.loadBookmarks();
    } catch (e) {
      console.error("Failed to delete bookmark folder:", e);
    }
  }

  // --- Site Settings / Hub (Security, Permissions, Storage) ---
  async openSiteSettings() {
    const url = this.activeTab()?.url || "";
    if (!url) return;
    this.clearAutoHideTimer();
    this.isMenuOpen.set(false);
    this.isDrawerOpen.set(false);
    this.isSiteSettingsOpen.set(true);
    this.cdr.detectChanges();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("show_overlay", { mode: "full" });
    } catch (_e) {}
  }

  async closeSiteSettings() {
    this.isSiteSettingsOpen.set(false);
    this.cdr.detectChanges();
    await this.closeDrawerAndHide();
  }

  // --- Security / Certificate Viewer ---
  async openCertModal() {
    const url = this.activeTab()?.url || "";
    if (!url) return;
    this.clearAutoHideTimer();
    this.isMenuOpen.set(false);
    this.isDrawerOpen.set(false);

    const state = this.securityState();
    let domain = "";
    try {
      domain = new URL(url).hostname;
    } catch (_e) {}

    if (state === "http") {
      this.certModalInfo.set({
        status: "http",
        domain,
        subject: "",
        issuer: "",
        altNames: [],
        details: "",
      });
    } else {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        const res = await invoke<TlsCheckResult>("check_tls_certificate", { url });
        this.certModalInfo.set({
          status: state === "insecure" ? "insecure" : "https",
          domain: res.domain || domain,
          subject: res.certificate_subject,
          issuer: res.certificate_issuer,
          altNames: res.alt_names || [],
          details: res.details,
        });
      } catch (_e) {
        this.certModalInfo.set({
          status: state === "insecure" ? "insecure" : "https",
          domain,
          subject: "",
          issuer: "",
          altNames: [],
          details: "",
        });
      }
    }

    this.cdr.detectChanges();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("show_overlay", { mode: "full" });
    } catch (_e) {}
  }

  async closeCertModal() {
    this.certModalInfo.set(null);
    this.cdr.detectChanges();
    await this.closeDrawerAndHide();
  }

  // --- History ---
  async loadHistory(query: string = "") {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const entries = await invoke<HistoryEntry[]>("get_history", { query, limit: 250 });
      this.historyEntries.set(entries || []);
      this.cdr.detectChanges();
    } catch (e) {
      console.warn("Failed to load history:", e);
    }
  }

  async openHistory() {
    this.clearAutoHideTimer();
    this.isMenuOpen.set(false);
    this.isDrawerOpen.set(false);
    await this.loadHistory("");
    this.isHistoryOpen.set(true);
    this.cdr.detectChanges();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("show_overlay", { mode: "full" });
    } catch (_e) {}
  }

  async closeHistory() {
    this.isHistoryOpen.set(false);
    this.cdr.detectChanges();
    await this.closeDrawerAndHide();
  }

  async openHistoryUrl(url: string, newTab: boolean) {
    this.isHistoryOpen.set(false);
    this.cdr.detectChanges();
    if (newTab || !this.activeTab()) {
      await this.createTab(url);
      await this.closeDrawerAndHide();
    } else {
      await this.executeNavigation(url);
    }
  }

  async deleteHistoryEntry(id: number) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("delete_history_entry", { id });
      this.historyEntries.update((list) => list.filter((e) => e.id !== id));
      this.cdr.detectChanges();
    } catch (e) {
      console.error("Failed to delete history entry:", e);
    }
  }

  async clearAllHistory() {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("clear_all_history");
      this.historyEntries.set([]);
      this.cdr.detectChanges();
    } catch (e) {
      console.error("Failed to clear history:", e);
    }
  }

  // --- Site Permissions & Audio Controls ---
  async respondPermission(allow: boolean) {
    const req = this.permissionPrompt();
    if (!req) return;
    const remember = this.permissionRemember();
    this.permissionPrompt.set(null);
    this.cdr.detectChanges();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("respond_permission_request", {
        requestId: req.requestId,
        allow,
        remember,
      });
    } catch (e) {
      console.error("Failed to respond to permission request:", e);
    }
    await this.closeDrawerAndHide();
  }

  async dismissPermission() {
    const req = this.permissionPrompt();
    if (!req) return;
    this.permissionPrompt.set(null);
    this.cdr.detectChanges();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("respond_permission_request", {
        requestId: req.requestId,
        allow: false,
        remember: false,
      });
    } catch (_e) {}
    await this.closeDrawerAndHide();
  }

  async toggleTabMute(tab: Tab, event: MouseEvent) {
    event.stopPropagation();
    const nextMuted = !tab.isMuted;
    this.tabs.update((list) =>
      list.map((t) => (t.id === tab.id ? { ...t, isMuted: nextMuted } : t))
    );
    this.cdr.detectChanges();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("set_tab_muted", { tabId: tab.id, muted: nextMuted });
    } catch (e) {
      console.error("Failed to toggle tab mute:", e);
    }
  }

  async deleteSitePermission(id: number) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("delete_site_permission", { id });
      this.sitePermissions.update((list) => list.filter((p) => p.id !== id));
      this.cdr.detectChanges();
    } catch (e) {
      console.error("Failed to delete site permission:", e);
    }
  }

  async openPermissions() {
    this.clearAutoHideTimer();
    this.isMenuOpen.set(false);
    this.isDrawerOpen.set(false);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const perms = await invoke<SitePermissionEntry[]>("get_site_permissions");
      this.sitePermissions.set(perms || []);
    } catch (_e) {}
    this.isPermissionsOpen.set(true);
    this.cdr.detectChanges();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("show_overlay", { mode: "full" });
    } catch (_e) {}
  }

  async closePermissions() {
    this.isPermissionsOpen.set(false);
    this.cdr.detectChanges();
    await this.closeDrawerAndHide();
  }

  async openProfiles() {
    this.clearAutoHideTimer();
    this.isMenuOpen.set(false);
    this.isDrawerOpen.set(false);
    this.isProfilesOpen.set(true);
    this.cdr.detectChanges();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("show_overlay", { mode: "full" });
    } catch (_e) {}
  }

  async closeProfiles() {
    this.isProfilesOpen.set(false);
    this.cdr.detectChanges();
    await this.closeDrawerAndHide();
  }

  async openAbout() {
    this.clearAutoHideTimer();
    this.isMenuOpen.set(false);
    this.isDrawerOpen.set(false);
    this.isAboutOpen.set(true);
    this.cdr.detectChanges();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("show_overlay", { mode: "full" });
    } catch (_e) {}
  }

  async closeAbout() {
    this.isAboutOpen.set(false);
    this.cdr.detectChanges();
    await this.closeDrawerAndHide();
  }

  // --- Developer Tools (F12 / Ctrl+Shift+I) ---
  async openDevTools() {
    const tabId = this.activeTabId();
    if (!tabId || !this.hasActiveWebpage()) return;
    this.isMenuOpen.set(false);
    await this.closeDrawerAndHide();
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("open_devtools", { tabId });
    } catch (e) {
      console.error("Failed to open DevTools:", e);
    }
  }
}