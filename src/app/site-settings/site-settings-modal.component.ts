import { Component, EventEmitter, Input, OnInit, Output, ChangeDetectorRef } from "@angular/core";
import { CommonModule } from "@angular/common";
import { FormsModule } from "@angular/forms";
import { invoke } from "@tauri-apps/api/core";

export interface SiteCookie {
  name: string;
  value: string;
  domain: string;
  path: string;
  is_secure: boolean;
  is_http_only: boolean;
}

export interface KeyValuePair {
  key: string;
  value: string;
}

export interface SitePermissionEntry {
  id: number;
  origin: string;
  permission_type: string;
  decision: string;
}

@Component({
  selector: "app-site-settings-modal",
  standalone: true,
  imports: [CommonModule, FormsModule],
  templateUrl: "./site-settings-modal.component.html",
  styleUrl: "./site-settings-modal.component.css",
})
export class SiteSettingsModalComponent implements OnInit {
  @Input() siteUrl: string = "";
  @Input() activeTabId: string | null = null;

  // Aliases for compatibility
  @Input() set currentUrl(val: string) { if (val) this.siteUrl = val; }
  get currentUrl(): string { return this.siteUrl; }
  @Input() set currentTabId(val: string | null) { if (val) this.activeTabId = val; }
  get currentTabId(): string | null { return this.activeTabId; }
  @Input() securityState: "https" | "http" | "insecure" | "none" = "none";
  @Input() certDetails: any = null;
  @Input() permissions: SitePermissionEntry[] = [];
  @Input() zoomPercent: number = 100;
  @Input() tabShortcut: string = "";

  @Output() close = new EventEmitter<void>();
  @Output() resetPermission = new EventEmitter<number>();
  @Output() openCertModal = new EventEmitter<void>();
  @Output() zoomChange = new EventEmitter<"in" | "out" | "reset">();
  @Output() tabShortcutChange = new EventEmitter<string>();

  activeTab: "storage" | "permissions" | "settings" | "security" = "storage";
  storageSubTab: "cookies" | "local" | "session" | "indexeddb" = "cookies";
  adblockDisabled: boolean = false;

  domain: string = "";
  origin: string = "";

  // Storage Data
  cookies: SiteCookie[] = [];
  localStorageItems: KeyValuePair[] = [];
  sessionStorageItems: KeyValuePair[] = [];
  indexedDbNames: string[] = [];

  // Search & Edit
  cookieFilter: string = "";
  storageFilter: string = "";
  editingKey: string | null = null;
  editingValue: string = "";

  isLoading: boolean = false;
  statusMessage: string = "";
  certInfo: {
    domain: string;
    subject: string;
    issuer: string;
    altNames: string[];
    details: string;
  } | null = null;
  certLoading: boolean = false;

  constructor(private cdr: ChangeDetectorRef) {}

  ngOnInit() {
    this.extractDomain();
    this.loadAdblockSetting();
    this.loadAllSiteData();
  }

  ngOnChanges() {
    this.extractDomain();
    this.loadAdblockSetting();
    this.loadAllSiteData();
  }

  extractDomain() {
    try {
      const urlToParse = this.siteUrl || this.currentUrl;
      if (urlToParse) {
        const parsed = new URL(urlToParse);
        this.domain = parsed.hostname;
        this.origin = parsed.origin;
      }
    } catch {
      this.domain = this.siteUrl || this.currentUrl;
      this.origin = this.domain;
    }
  }

  get filteredCookies(): SiteCookie[] {
    if (!this.cookieFilter) return this.cookies;
    const q = this.cookieFilter.toLowerCase();
    return this.cookies.filter(c => c.name.toLowerCase().includes(q) || c.value.toLowerCase().includes(q));
  }

  get filteredLocalStorage(): KeyValuePair[] {
    if (!this.storageFilter) return this.localStorageItems;
    const q = this.storageFilter.toLowerCase();
    return this.localStorageItems.filter(item => item.key.toLowerCase().includes(q) || item.value.toLowerCase().includes(q));
  }

  get filteredSessionStorage(): KeyValuePair[] {
    if (!this.storageFilter) return this.sessionStorageItems;
    const q = this.storageFilter.toLowerCase();
    return this.sessionStorageItems.filter(item => item.key.toLowerCase().includes(q) || item.value.toLowerCase().includes(q));
  }

  get sitePermissions(): SitePermissionEntry[] {
    if (!this.domain && !this.origin) return this.permissions;
    const d = (this.domain || "").toLowerCase();
    const o = (this.origin || "").toLowerCase();
    return this.permissions.filter(p => {
      const orig = (p.origin || "").toLowerCase();
      return (d && orig.includes(d)) || (o && orig.includes(o));
    });
  }

  async loadPermissions() {
    try {
      const res = await invoke<SitePermissionEntry[]>("get_site_permissions");
      this.permissions = res || [];
    } catch (e) {
      console.warn("Failed to load site permissions:", e);
    }
  }

  async loadAllSiteData() {
    this.isLoading = true;
    this.statusMessage = "";
    this.cdr.detectChanges();

    try {
      // 1. Load Cookies
      if (this.domain) {
        try {
          this.cookies = await invoke<SiteCookie[]>("get_site_cookies", { domain: this.domain });
        } catch (e) {
          console.warn("Failed to load cookies from SQLite:", e);
        }
      }

      // 2. Load LocalStorage & SessionStorage & IndexedDB
      if (this.domain) {
        try {
          const res = await invoke<any>("get_site_storage_data", {
            tab_id: this.activeTabId || this.currentTabId || null,
            domain: this.domain,
          });
          if (res) {
            this.localStorageItems = res.local_storage || [];
            this.sessionStorageItems = res.session_storage || [];
            this.indexedDbNames = res.indexed_db || res.indexed_db_names || [];
          }
        } catch (e) {
          console.warn("Failed to load storage data:", e);
        }
      }

      // 3. Load Permissions
      await this.loadPermissions();

      const effectiveUrl = this.siteUrl || this.currentUrl;
      if (effectiveUrl && effectiveUrl.startsWith("https")) {
        await this.loadCertDetails(effectiveUrl);
      }
    } finally {
      this.isLoading = false;
      this.cdr.detectChanges();
    }
  }

  async loadCertDetails(url: string) {
    this.certLoading = true;
    try {
      const res = await invoke<any>("check_tls_certificate", { url });
      if (res) {
        this.certInfo = {
          domain: res.domain || this.domain,
          subject: res.certificate_subject || "",
          issuer: res.certificate_issuer || "",
          altNames: res.alt_names || [],
          details: res.details || "",
        };
      }
    } catch (e) {
      console.warn("Failed to load certificate details:", e);
    } finally {
      this.certLoading = false;
      this.cdr.detectChanges();
    }
  }

  // --- Cookie Actions ---
  async deleteCookie(cookie: SiteCookie) {
    try {
      await invoke("delete_site_cookie", {
        name: cookie.name,
        host: cookie.domain || this.domain,
      });
      this.cookies = this.cookies.filter(c => c.name !== cookie.name);
      this.showStatus(`Cookie "${cookie.name}" deleted`);
    } catch (e) {
      this.showStatus("Error deleting cookie");
    }
  }

  async clearAllCookies() {
    if (!confirm(`Delete all cookies for ${this.domain}?`)) return;
    try {
      await invoke("clear_site_cookies", { domain: this.domain });
      this.cookies = [];
      this.showStatus("All cookies cleared");
    } catch (e) {
      this.showStatus("Error clearing cookies");
    }
  }

  // --- LocalStorage Actions ---
  startEditStorage(item: KeyValuePair) {
    this.editingKey = item.key;
    this.editingValue = item.value;
  }

  cancelEditStorage() {
    this.editingKey = null;
    this.editingValue = "";
  }

  async saveStorageEdit(type: "local" | "session") {
    if (!this.editingKey) return;
    const script = type === "local"
      ? `localStorage.setItem(${JSON.stringify(this.editingKey)}, ${JSON.stringify(this.editingValue)});`
      : `sessionStorage.setItem(${JSON.stringify(this.editingKey)}, ${JSON.stringify(this.editingValue)});`;

    try {
      await invoke("eval_js_in_tab", { tab_id: this.currentTabId, script });
      if (type === "local") {
        const item = this.localStorageItems.find(i => i.key === this.editingKey);
        if (item) item.value = this.editingValue;
      } else {
        const item = this.sessionStorageItems.find(i => i.key === this.editingKey);
        if (item) item.value = this.editingValue;
      }
      this.editingKey = null;
      this.showStatus("Item updated");
    } catch (e) {
      this.showStatus("Failed to update item");
    }
  }

  async deleteStorageItem(key: string, type: "local" | "session") {
    const script = type === "local"
      ? `localStorage.removeItem(${JSON.stringify(key)});`
      : `sessionStorage.removeItem(${JSON.stringify(key)});`;

    try {
      await invoke("eval_js_in_tab", { tab_id: this.currentTabId, script });
      if (type === "local") {
        this.localStorageItems = this.localStorageItems.filter(i => i.key !== key);
      } else {
        this.sessionStorageItems = this.sessionStorageItems.filter(i => i.key !== key);
      }
      this.showStatus(`Deleted "${key}"`);
    } catch (e) {
      this.showStatus("Failed to delete item");
    }
  }

  async clearStorage(type: "local" | "session") {
    const name = type === "local" ? "Local Storage" : "Session Storage";
    if (!confirm(`Clear all ${name} for ${this.domain}?`)) return;

    const script = type === "local" ? "localStorage.clear();" : "sessionStorage.clear();";
    try {
      await invoke("eval_js_in_tab", { tab_id: this.currentTabId, script });
      if (type === "local") this.localStorageItems = [];
      else this.sessionStorageItems = [];
      this.showStatus(`${name} cleared`);
    } catch (e) {
      this.showStatus(`Failed to clear ${name}`);
    }
  }

  // --- IndexedDB Actions ---
  async deleteIndexedDb(dbName: string) {
    if (!confirm(`Delete database "${dbName}"?`)) return;
    const script = `indexedDB.deleteDatabase(${JSON.stringify(dbName)});`;
    try {
      await invoke("eval_js_in_tab", { tab_id: this.currentTabId, script });
      this.indexedDbNames = this.indexedDbNames.filter(name => name !== dbName);
      this.showStatus(`Database "${dbName}" deleted`);
    } catch (e) {
      this.showStatus("Failed to delete IndexedDB");
    }
  }

  // --- Clear All Site Data ---
  async clearAllSiteData() {
    if (!confirm(`Are you sure you want to delete ALL site data (cookies, storage, and databases) for ${this.domain}?`)) {
      return;
    }
    await this.clearAllCookies();
    await this.clearStorage("local");
    await this.clearStorage("session");
    for (const db of [...this.indexedDbNames]) {
      await this.deleteIndexedDb(db);
    }
    this.showStatus("All site storage & cookies wiped clean");
  }

  async onResetPermission(id: number) {
    try {
      await invoke("delete_site_permission", { id });
      this.permissions = this.permissions.filter(p => p.id !== id);
      this.resetPermission.emit(id);
      this.showStatus("Permission reset");
      this.cdr.detectChanges();
    } catch (e) {
      console.error("Error resetting permission:", e);
      this.showStatus("Failed to reset permission");
    }
  }

  showStatus(msg: string) {
    this.statusMessage = msg;
    this.cdr.detectChanges();
    setTimeout(() => {
      this.statusMessage = "";
      this.cdr.detectChanges();
    }, 3000);
  }

  loadAdblockSetting() {
    if (!this.domain) {
      this.adblockDisabled = false;
      return;
    }
    try {
      const raw = localStorage.getItem("yab_adblock_disabled_domains");
      const list: string[] = raw ? JSON.parse(raw) : [];
      this.adblockDisabled = list.includes(this.domain);
    } catch {
      this.adblockDisabled = false;
    }
  }

  toggleAdblock(disabled: boolean) {
    this.adblockDisabled = disabled;
    if (!this.domain) return;
    try {
      const raw = localStorage.getItem("yab_adblock_disabled_domains");
      const list: string[] = raw ? JSON.parse(raw) : [];
      const updated = disabled
        ? Array.from(new Set([...list, this.domain]))
        : list.filter((d) => d !== this.domain);
      localStorage.setItem("yab_adblock_disabled_domains", JSON.stringify(updated));
      this.showStatus(disabled ? "Ad block disabled for this site" : "Ad block enabled for this site");
    } catch {
      // Ignore storage errors
    }
  }

  onTabShortcutInput(val: string) {
    const cleaned = (val || "").replace(/[^a-zA-Z]/g, "").slice(-1).toUpperCase();
    this.tabShortcut = cleaned;
    this.tabShortcutChange.emit(cleaned);
  }

  clearTabShortcut() {
    this.tabShortcut = "";
    this.tabShortcutChange.emit("");
  }
}
