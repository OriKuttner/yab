import { Component, EventEmitter, Output, HostListener, OnInit, ChangeDetectorRef } from '@angular/core';

@Component({
  selector: 'app-about-modal',
  standalone: true,
  templateUrl: './about-modal.component.html',
  styleUrls: ['./about-modal.component.css']
})
export class AboutModalComponent implements OnInit {
  @Output() close = new EventEmitter<void>();

  appName = 'Vector Browser';
  appVersion = '0.1-0';
  engineInfo = 'WebKitGTK / Tauri v2';
  osInfo = 'Linux (X11 / MATE)';
  license = 'Open Source (MIT License)';
  githubUrl = 'https://github.com/ori-kuttner/yab';

  copied = false;

  constructor(private cdr: ChangeDetectorRef) {}

  async ngOnInit() {
    try {
      const { getVersion } = await import('@tauri-apps/api/app');
      const rawVersion = await getVersion();
      this.appVersion = this.formatDisplayVersion(rawVersion);
      this.cdr.detectChanges();
    } catch (_e) {
      // Keep default fallback
    }
  }

  private formatDisplayVersion(version: string): string {
    const lastDotIndex = version.lastIndexOf('.');
    if (lastDotIndex !== -1) {
      return version.substring(0, lastDotIndex) + '-' + version.substring(lastDotIndex + 1);
    }
    return version;
  }

  @HostListener('document:keydown.escape')
  onEscape() {
    this.close.emit();
  }

  copyInfo() {
    const text = `${this.appName} v${this.appVersion}\nEngine: ${this.engineInfo}\nOS: ${this.osInfo}`;
    navigator.clipboard.writeText(text).then(() => {
      this.copied = true;
      setTimeout(() => {
        this.copied = false;
      }, 2000);
    });
  }
}
