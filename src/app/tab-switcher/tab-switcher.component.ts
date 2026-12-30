import { Component, HostListener, OnInit, OnDestroy } from "@angular/core";
import { CommonModule } from "@angular/common";
import { FormsModule } from "@angular/forms";
import { invoke } from "@tauri-apps/api/core";
import { listen, UnlistenFn } from "@tauri-apps/api/event";

export interface TabSwitcherItem {
  tab_id: string;
  url: string;
  title: string;
  is_active: boolean;
}

@Component({
  selector: "app-tab-switcher",
  standalone: true,
  imports: [CommonModule, FormsModule],
  template: `
    <div class="switcher-shell">
      <div class="switcher-header" data-tauri-drag-region>
        <span class="switcher-title" data-tauri-drag-region>Tabs ({{ filteredTabs.length }})</span>
        <div class="header-actions">
          <button
            class="icon-btn"
            [class.pinned]="isPinned"
            (click)="togglePin()"
            [title]="isPinned ? 'Unpin window' : 'Pin to top-right'"
          >
            {{ isPinned ? "Pinned" : "Pin" }}
          </button>
          <button class="icon-btn close-btn" (click)="close()" title="Close (Esc)">
            ✕
          </button>
        </div>
      </div>

      <div class="search-bar">
        <input
          type="text"
          [(ngModel)]="query"
          class="search-input"
          autofocus
        />
      </div>

      <div class="tab-list">
        <button
          *ngFor="let tab of filteredTabs"
          class="tab-item"
          [class.active]="tab.is_active"
          (click)="selectTab(tab)"
        >
          <span class="tab-title">{{ tab.title || tab.url }}</span>
          <span class="tab-url">{{ tab.url }}</span>
        </button>
        <div *ngIf="filteredTabs.length === 0" class="empty-state">
          No matching tabs
        </div>
      </div>
    </div>
  `,
  styles: [
    `
      :host {
        display: block;
        width: 100vw;
        height: 100vh;
        overflow: hidden;
        background: #18181b;
        color: #f4f4f5;
        font-family: system-ui, -apple-system, sans-serif;
        border: 1px solid #3f3f46;
        box-sizing: border-box;
      }

      .switcher-shell {
        display: flex;
        flex-direction: column;
        height: 100%;
      }

      .switcher-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        padding: 8px 12px;
        background: #27272a;
        border-bottom: 1px solid #3f3f46;
        user-select: none;
        cursor: move;
      }

      .switcher-title {
        font-size: 13px;
        font-weight: 600;
        color: #e4e4e7;
      }

      .header-actions {
        display: flex;
        align-items: center;
        gap: 6px;
      }

      .icon-btn {
        background: #3f3f46;
        color: #e4e4e7;
        border: none;
        border-radius: 4px;
        padding: 3px 8px;
        font-size: 11px;
        cursor: pointer;
      }

      .icon-btn:hover {
        background: #52525b;
      }

      .icon-btn.pinned {
        background: #2563eb;
        color: #ffffff;
      }

      .close-btn {
        padding: 3px 7px;
      }

      .search-bar {
        padding: 8px 10px;
        border-bottom: 1px solid #27272a;
      }

      .search-input {
        width: 100%;
        box-sizing: border-box;
        padding: 6px 10px;
        border-radius: 6px;
        border: 1px solid #3f3f46;
        background: #09090b;
        color: #f4f4f5;
        font-size: 13px;
        outline: none;
      }

      .search-input:focus {
        border-color: #3b82f6;
      }

      .tab-list {
        flex: 1;
        overflow-y: auto;
        padding: 6px;
        display: flex;
        flex-direction: column;
        gap: 4px;
      }

      .tab-item {
        display: flex;
        flex-direction: column;
        align-items: flex-start;
        width: 100%;
        text-align: left;
        padding: 8px 10px;
        border: none;
        border-radius: 6px;
        background: transparent;
        color: #e4e4e7;
        cursor: pointer;
      }

      .tab-item:hover {
        background: #27272a;
      }

      .tab-item.active {
        background: #1e3a8a;
      }

      .tab-title {
        font-size: 13px;
        font-weight: 500;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
        width: 100%;
      }

      .tab-url {
        font-size: 11px;
        color: #a1a1aa;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
        width: 100%;
        margin-top: 2px;
      }

      .empty-state {
        padding: 16px;
        text-align: center;
        color: #71717a;
        font-size: 13px;
      }
    `,
  ],
})
export class TabSwitcherComponent implements OnInit, OnDestroy {
  tabs: TabSwitcherItem[] = [];
  query = "";
  isPinned = false;
  private unlistenRefresh: UnlistenFn | null = null;

  get filteredTabs(): TabSwitcherItem[] {
    const q = this.query.trim().toLowerCase();
    if (!q) return this.tabs;
    return this.tabs.filter(
      (t) =>
        t.title.toLowerCase().includes(q) || t.url.toLowerCase().includes(q)
    );
  }

  async ngOnInit(): Promise<void> {
    await this.loadTabs();
    this.unlistenRefresh = await listen("tab-switcher-refresh", async () => {
      await this.loadTabs();
    });
  }

  ngOnDestroy(): void {
    if (this.unlistenRefresh) {
      this.unlistenRefresh();
    }
  }

  @HostListener("window:focus")
  async onFocus(): Promise<void> {
    await this.loadTabs();
  }

  @HostListener("document:keydown.escape")
  onEscape(): void {
    this.close();
  }

  async loadTabs(): Promise<void> {
    try {
      this.tabs = await invoke<TabSwitcherItem[]>("get_open_tabs");
    } catch (err) {
      console.error("Failed to load tabs:", err);
    }
  }

  async togglePin(): Promise<void> {
    this.isPinned = !this.isPinned;
    if (this.isPinned) {
      await invoke("position_tab_switcher_top_right");
    }
  }

  async selectTab(tab: TabSwitcherItem): Promise<void> {
    await invoke("select_tab_from_switcher", { tabId: tab.tab_id });
    this.tabs = this.tabs.map((t) => ({
      ...t,
      is_active: t.tab_id === tab.tab_id,
    }));
    if (!this.isPinned) {
      await this.close();
    }
  }

  async close(): Promise<void> {
    await invoke("close_tab_switcher");
  }
}
