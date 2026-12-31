import { Component, EventEmitter, Input, OnInit, Output, ChangeDetectorRef } from "@angular/core";
import { CommonModule } from "@angular/common";
import { FormsModule } from "@angular/forms";
import { invoke } from "@tauri-apps/api/core";

export interface BrowserSettings {
  ask_download_location: boolean;
  default_download_dir: string;
  omnibox_autocomplete: boolean;
  search_engine: string;
  custom_search_url: string;
  restore_session: boolean;
  auto_hide_delay_ms: number;
  default_zoom: number;
  password_manager_enabled: boolean;
  tab_freeze_minutes: number;
  disable_cors: boolean;
  profiles: string[];
}

export const DEFAULT_SETTINGS: BrowserSettings = {
  ask_download_location: true,
  default_download_dir: "",
  omnibox_autocomplete: true,
  search_engine: "duckduckgo",
  custom_search_url: "",
  restore_session: false,
  auto_hide_delay_ms: 5000,
  default_zoom: 1.0,
  password_manager_enabled: true,
  tab_freeze_minutes: 30,
  disable_cors: false,
  profiles: ["default", "work", "personal"],
};

@Component({
  selector: "app-settings-modal",
  standalone: true,
  imports: [CommonModule, FormsModule],
  templateUrl: "./settings-modal.component.html",
  styleUrl: "./settings-modal.component.css",
})
export class SettingsModalComponent implements OnInit {
  @Input({ required: true }) settings!: BrowserSettings;
  @Output() close = new EventEmitter<void>();
  @Output() settingChange = new EventEmitter<{
    key: keyof BrowserSettings;
    value: BrowserSettings[keyof BrowserSettings];
  }>();
  @Output() clearBrowsingData = new EventEmitter<void>();

  newProfileName = "";

  // User-Agent state
  currentUserAgent = typeof navigator !== "undefined" ? navigator.userAgent : "";
  defaultUserAgent = typeof navigator !== "undefined" ? navigator.userAgent : "";
  customUserAgent = typeof navigator !== "undefined" ? navigator.userAgent : "";
  selectedPreset = "custom";
  uaSaveStatus: "idle" | "saving" | "saved" | "error" = "idle";
  uaSaveMessage = "";

  readonly uaPresets = [
    {
      label: "Native / VectorBrowser (Default)",
      value: "default",
      ua: "",
    },
    {
      label: "Chrome 131 (Linux Desktop)",
      value: "chrome_linux",
      ua: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    },
    {
      label: "Chrome 131 (Windows 10/11 Desktop)",
      value: "chrome_win",
      ua: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    },
    {
      label: "Firefox 133 (Linux Desktop)",
      value: "firefox_linux",
      ua: "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0",
    },
    {
      label: "Safari 18 (macOS Desktop)",
      value: "safari_mac",
      ua: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15",
    },
    {
      label: "iPhone 16 / Safari (iOS Mobile)",
      value: "iphone_mobile",
      ua: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1",
    },
    {
      label: "Pixel 8 / Chrome (Android Mobile)",
      value: "android_mobile",
      ua: "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.6778.200 Mobile Safari/537.36",
    },
    {
      label: "iPad / Safari (Tablet)",
      value: "ipad_tablet",
      ua: "Mozilla/5.0 (iPad; CPU OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1",
    },
  ];

  constructor(private cdr: ChangeDetectorRef) {}

  async ngOnInit() {
    await this.loadUserAgent();
  }

  async loadUserAgent() {
    try {
      const fetchedUa = await invoke<string>("get_user_agent");
      const fetchedDef = await invoke<string>("get_default_user_agent");
      if (fetchedUa && fetchedUa.trim().length > 0) {
        this.currentUserAgent = fetchedUa.trim();
      }
      if (fetchedDef && fetchedDef.trim().length > 0) {
        this.defaultUserAgent = fetchedDef.trim();
        this.uaPresets[0].ua = fetchedDef.trim();
      }
    } catch (e) {
      console.error("Failed to load user agent via invoke:", e);
      if (typeof navigator !== "undefined" && navigator.userAgent) {
        this.currentUserAgent = navigator.userAgent;
        this.defaultUserAgent = navigator.userAgent;
      }
    }
    this.customUserAgent = this.currentUserAgent || (typeof navigator !== "undefined" ? navigator.userAgent : "");
    this.detectPreset();
    this.cdr.detectChanges();
  }

  detectPreset() {
    const found = this.uaPresets.find((p) => p.ua === this.customUserAgent);
    if (found) {
      this.selectedPreset = found.value;
    } else if (this.customUserAgent === this.defaultUserAgent) {
      this.selectedPreset = "default";
    } else {
      this.selectedPreset = "custom";
    }
  }

  onPresetChange(value: string) {
    this.selectedPreset = value;
    if (value === "default") {
      this.customUserAgent = this.defaultUserAgent;
    } else {
      const match = this.uaPresets.find((p) => p.value === value);
      if (match && match.ua) {
        this.customUserAgent = match.ua;
      }
    }
  }

  async applyUserAgent() {
    this.uaSaveStatus = "saving";
    this.cdr.detectChanges();
    try {
      const uaToSend = this.customUserAgent.trim();
      await invoke("set_user_agent", { userAgent: uaToSend });
      this.currentUserAgent = uaToSend || this.defaultUserAgent;
      this.uaSaveStatus = "saved";
      this.uaSaveMessage = "User-Agent updated successfully!";
      this.detectPreset();
      this.cdr.detectChanges();
      setTimeout(() => {
        if (this.uaSaveStatus === "saved") {
          this.uaSaveStatus = "idle";
          this.cdr.detectChanges();
        }
      }, 3000);
    } catch (e: any) {
      this.uaSaveStatus = "error";
      this.uaSaveMessage = typeof e === "string" ? e : "Failed to update User-Agent";
      this.cdr.detectChanges();
    }
  }

  async resetUserAgent() {
    this.selectedPreset = "default";
    this.customUserAgent = this.defaultUserAgent;
    await this.applyUserAgent();
  }

  onUpdate<K extends keyof BrowserSettings>(key: K, value: BrowserSettings[K]) {
    this.settingChange.emit({ key, value });
  }

  addProfile() {
    const clean = this.newProfileName.trim().replace(/[^a-zA-Z0-9_-]/g, "");
    if (!clean || this.settings.profiles.includes(clean)) return;
    this.onUpdate("profiles", [...this.settings.profiles, clean]);
    this.newProfileName = "";
  }

  removeProfile(name: string) {
    if (name === "default") return;
    this.onUpdate(
      "profiles",
      this.settings.profiles.filter((p) => p !== name)
    );
  }
}