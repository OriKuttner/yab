import { Component, EventEmitter, Input, Output } from "@angular/core";
import { CommonModule } from "@angular/common";

@Component({
  selector: "app-profiles-modal",
  standalone: true,
  imports: [CommonModule],
  templateUrl: "./profiles-modal.component.html",
  styleUrl: "./profiles-modal.component.css",
})
export class ProfilesModalComponent {
  @Input() profiles: string[] = ["default"];
  @Output() close = new EventEmitter<void>();
  @Output() profilesChange = new EventEmitter<string[]>();

  newProfileName = "";

  addProfile() {
    const clean = this.newProfileName.trim().replace(/[^a-zA-Z0-9_-]/g, "");
    if (!clean || this.profiles.includes(clean)) return;
    this.profilesChange.emit([...this.profiles, clean]);
    this.newProfileName = "";
  }

  removeProfile(name: string) {
    if (name === "default") return;
    this.profilesChange.emit(this.profiles.filter((p) => p !== name));
  }
}
