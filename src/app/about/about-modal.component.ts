import { Component, EventEmitter, Output, HostListener } from '@angular/core';

@Component({
  selector: 'app-about-modal',
  standalone: true,
  templateUrl: './about-modal.component.html',
  styleUrls: ['./about-modal.component.css']
})
export class AboutModalComponent {
  @Output() close = new EventEmitter<void>();

  appName = 'Vector Browser';
  appVersion = '0.1.0';
  engineInfo = 'WebKitGTK / Tauri v2';
  osInfo = 'Linux (X11 / MATE)';
  license = 'Open Source (MIT License)';
  githubUrl = 'https://github.com/ori-kuttner/yab';

  copied = false;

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
