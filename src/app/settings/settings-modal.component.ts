import { Component, EventEmitter, Input, Output } from "@angular/core";
import { CommonModule } from "@angular/common";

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
};

@Component({
  selector: "app-settings-modal",
  standalone: true,
  imports: [CommonModule],
  templateUrl: "./settings-modal.component.html",
  styleUrl: "./settings-modal.component.css",
})
export class SettingsModalComponent {
  @Input({ required: true }) settings!: BrowserSettings;
  @Output() close = new EventEmitter<void>();
  @Output() settingChange = new EventEmitter<{
    key: keyof BrowserSettings;
    value: BrowserSettings[keyof BrowserSettings];
  }>();
  @Output() clearBrowsingData = new EventEmitter<void>();

  onUpdate<K extends keyof BrowserSettings>(key: K, value: BrowserSettings[K]) {
    this.settingChange.emit({ key, value });
  }
}
