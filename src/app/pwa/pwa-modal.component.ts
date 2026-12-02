import { Component, EventEmitter, Output, HostListener, OnInit, ChangeDetectorRef } from '@angular/core';
import { CommonModule } from '@angular/common';

export interface InstalledPwaApp {
  id: string;
  name: string;
  url: string;
  icon: string;
  desktop_file: string;
}

@Component({
  selector: 'app-pwa-modal',
  standalone: true,
  imports: [CommonModule],
  templateUrl: './pwa-modal.component.html',
  styleUrls: ['./pwa-modal.component.css']
})
export class PwaModalComponent implements OnInit {
  @Output() close = new EventEmitter<void>();

  installedApps: InstalledPwaApp[] = [];
  isLoading = true;
  actionMessage: string | null = null;
  actionMessageType: 'success' | 'error' = 'success';

  constructor(private cdr: ChangeDetectorRef) {}

  async ngOnInit() {
    await this.loadApps();
  }

  async loadApps() {
    this.isLoading = true;
    try {
      const { invoke } = await import('@tauri-apps/api/core');
      this.installedApps = await invoke<InstalledPwaApp[]>('list_installed_pwas');
    } catch (e: any) {
      console.error('Failed to list installed PWAs:', e);
      this.showMessage('Failed to load installed apps', 'error');
    } finally {
      this.isLoading = false;
      this.cdr.detectChanges();
    }
  }

  async clearData(app: InstalledPwaApp) {
    if (!confirm(`Are you sure you want to clear all data (LocalStorage, IndexedDB, Cookies) for ${app.name}?`)) {
      return;
    }

    try {
      const { invoke } = await import('@tauri-apps/api/core');
      await invoke('clear_pwa_storage', { url: app.url });
      this.showMessage(`Data cleared successfully for ${app.name}`, 'success');
    } catch (e: any) {
      console.error('Failed to clear PWA storage:', e);
      this.showMessage(`Failed to clear data: ${e.toString()}`, 'error');
    }
  }

  async uninstall(app: InstalledPwaApp) {
    if (!confirm(`Are you sure you want to uninstall ${app.name} and remove all shortcuts?`)) {
      return;
    }

    try {
      const { invoke } = await import('@tauri-apps/api/core');
      await invoke('uninstall_pwa', { desktopFile: app.desktop_file });
      this.showMessage(`${app.name} uninstalled successfully`, 'success');
      await this.loadApps();
    } catch (e: any) {
      console.error('Failed to uninstall PWA:', e);
      this.showMessage(`Failed to uninstall: ${e?.message || e?.toString() || e}`, 'error');
    }
  }

  private showMessage(msg: string, type: 'success' | 'error' = 'success') {
    this.actionMessage = msg;
    this.actionMessageType = type;
    this.cdr.detectChanges();
    const timeout = type === 'error' ? 12000 : 4000;
    setTimeout(() => {
      if (this.actionMessage === msg) {
        this.actionMessage = null;
        this.cdr.detectChanges();
      }
    }, timeout);
  }

  @HostListener('document:keydown.escape')
  onEscape() {
    this.close.emit();
  }
}
