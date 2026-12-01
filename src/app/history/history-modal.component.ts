import { Component, EventEmitter, Input, Output, computed, signal } from "@angular/core";
import { CommonModule } from "@angular/common";

export interface HistoryEntry {
  id: number;
  url: string;
  host: string;
  title: string;
  favicon: string;
  visit_count: number;
  last_visit_at: number;
}

@Component({
  selector: "app-history-modal",
  standalone: true,
  imports: [CommonModule],
  templateUrl: "./history-modal.component.html",
  styleUrl: "./history-modal.component.css",
})
export class HistoryModalComponent {
  @Input({ required: true }) set entries(val: HistoryEntry[]) {
    this._entries.set(val);
  }

  @Output() close = new EventEmitter<void>();
  @Output() openUrl = new EventEmitter<{ url: string; newTab: boolean }>();
  @Output() deleteEntry = new EventEmitter<number>();
  @Output() clearAll = new EventEmitter<void>();
  @Output() searchChange = new EventEmitter<string>();

  _entries = signal<HistoryEntry[]>([]);
  searchQuery = signal<string>("");

  groupedEntries = computed(() => {
    const list = this._entries();
    const groups = new Map<string, HistoryEntry[]>();
    for (const item of list) {
      const date = new Date(item.last_visit_at * 1000);
      const label = date.toLocaleDateString(undefined, {
        weekday: "short",
        year: "numeric",
        month: "short",
        day: "numeric",
      });
      if (!groups.has(label)) {
        groups.set(label, []);
      }
      groups.get(label)!.push(item);
    }
    return Array.from(groups.entries()).map(([dateLabel, items]) => ({
      dateLabel,
      items,
    }));
  });

  formatTime(ts: number): string {
    return new Date(ts * 1000).toLocaleTimeString(undefined, {
      hour: "2-digit",
      minute: "2-digit",
    });
  }

  onSearchInput(value: string) {
    this.searchQuery.set(value);
    this.searchChange.emit(value);
  }
}
