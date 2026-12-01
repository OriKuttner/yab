import { Component, EventEmitter, Input, Output } from "@angular/core";
import { CommonModule } from "@angular/common";

export interface CertInfo {
  status: "https" | "http" | "insecure";
  domain: string;
  subject: string;
  issuer: string;
  altNames: string[];
  details: string;
}

@Component({
  selector: "app-cert-modal",
  standalone: true,
  imports: [CommonModule],
  templateUrl: "./cert-modal.component.html",
  styleUrl: "./cert-modal.component.css",
})
export class CertModalComponent {
  @Input({ required: true }) cert!: CertInfo;
  @Output() close = new EventEmitter<void>();
}
