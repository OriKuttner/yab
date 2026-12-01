import { Component, EventEmitter, Input, Output, computed, signal } from "@angular/core";
import { CommonModule } from "@angular/common";

export interface BookmarkFolder {
  id: number;
  name: string;
  position: number;
}

export interface BookmarkItem {
  id: number;
  folder_id: number | null;
  title: string;
  url: string;
  favicon: string;
  position: number;
}

@Component({
  selector: "app-bookmarks-modal",
  standalone: true,
  imports: [CommonModule],
  templateUrl: "./bookmarks-modal.component.html",
  styleUrl: "./bookmarks-modal.component.css",
})
export class BookmarksModalComponent {
  @Input({ required: true }) set folders(val: BookmarkFolder[]) {
    this._folders.set(val);
  }
  @Input({ required: true }) set bookmarks(val: BookmarkItem[]) {
    this._bookmarks.set(val);
  }

  @Output() close = new EventEmitter<void>();
  @Output() openUrl = new EventEmitter<{ url: string; newTab: boolean }>();
  @Output() deleteBookmark = new EventEmitter<number>();
  @Output() moveBookmark = new EventEmitter<{ id: number; folderId: number | null }>();
  @Output() createFolder = new EventEmitter<string>();
  @Output() deleteFolder = new EventEmitter<number>();

  _folders = signal<BookmarkFolder[]>([]);
  _bookmarks = signal<BookmarkItem[]>([]);
  searchQuery = signal<string>("");
  newFolderName = signal<string>("");
  draggedBookmarkId = signal<number | null>(null);

  filteredBookmarks = computed(() => {
    const q = this.searchQuery().trim().toLowerCase();
    const list = this._bookmarks();
    if (!q) return list;
    return list.filter(
      (b) => b.title.toLowerCase().includes(q) || b.url.toLowerCase().includes(q)
    );
  });

  rootBookmarks = computed(() =>
    this.filteredBookmarks().filter((b) => b.folder_id === null)
  );

  bookmarksInFolder(folderId: number): BookmarkItem[] {
    return this.filteredBookmarks().filter((b) => b.folder_id === folderId);
  }

  onCreateFolder() {
    const name = this.newFolderName().trim();
    if (!name) return;
    this.createFolder.emit(name);
    this.newFolderName.set("");
  }

  onDragStart(id: number, event: DragEvent) {
    this.draggedBookmarkId.set(id);
    event.dataTransfer?.setData("text/plain", String(id));
  }

  onDropToFolder(folderId: number | null, event: DragEvent) {
    event.preventDefault();
    const raw = event.dataTransfer?.getData("text/plain");
    const id = this.draggedBookmarkId() ?? (raw ? Number(raw) : null);
    if (id !== null && !Number.isNaN(id)) {
      this.moveBookmark.emit({ id, folderId });
      this.draggedBookmarkId.set(null);
    }
  }
}
