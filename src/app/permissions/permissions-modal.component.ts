import { Component, EventEmitter, Input, Output } from "@angular/core";
import { CommonModule } from "@angular/common";

export interface SitePermissionEntry {
  id: number;
  origin: string;
  permission_type: string;
  decision: string;
}

@Component({
  selector: "app-permissions-modal",
  standalone: true,
  imports: [CommonModule],
  templateUrl: "./permissions-modal.component.html",
  styleUrl: "./permissions-modal.component.css",
})
export class PermissionsModalComponent {
  @Input() permissions: SitePermissionEntry[] = [];
  @Output() close = new EventEmitter<void>();
  @Output() resetPermission = new EventEmitter<number>();
}
