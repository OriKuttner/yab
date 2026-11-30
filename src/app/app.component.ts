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

  navigateToUrl(rawInput?: string) {
    let target = (rawInput ?? this.urlInputValue()).trim();
    if (!target) return;

    if (!target.startsWith("http://") && !target.startsWith("https://")) {
      if (target.includes(".") && !target.includes(" ")) {
        target = "https://" + target;
      } else {
        target = `https://duckduckgo.com/?q=${encodeURIComponent(target)}`;
      }
    }

    const currentActive = this.activeTab();
    if (!currentActive) {
      // Create a new tab if none exists
      this.createTab(target);
    } else {
      // Update existing tab
      this.tabs.update((tabs) =>
        tabs.map((tab) =>
          tab.id === currentActive.id
            ? { ...tab, url: target, title: target, isLoading: true }
            : tab
        )
      );
    }

    this.urlInputValue.set(target);
    this.isInputFocused.set(false);
    const input = document.getElementById("url-input") as HTMLInputElement;
    if (input) input.blur();
  }

  createTab(url: string = "") {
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

    if (!url) {
      this.focusUrlInput();
    }
  }

  closeTab(tabId: string, event?: MouseEvent) {
    if (event) event.stopPropagation();

    const remaining = this.tabs().filter((t) => t.id !== tabId);
    this.tabs.set(remaining);

    if (this.activeTabId() === tabId) {
      if (remaining.length > 0) {
        const lastTab = remaining[remaining.length - 1];
        this.activeTabId.set(lastTab.id);
        this.urlInputValue.set(lastTab.url);
      } else {
        this.activeTabId.set(null);
        this.urlInputValue.set("");
      }
    }
  }

  selectTab(tabId: string) {
    const tab = this.tabs().find((t) => t.id === tabId);
    if (tab) {
      this.activeTabId.set(tabId);
      this.urlInputValue.set(tab.url);
    }
  }
}