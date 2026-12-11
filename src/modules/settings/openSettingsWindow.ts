// Modified for Dok from Terax by Crynta. See NOTICE.
import { invoke } from "@tauri-apps/api/core";

export type SettingsTab =
  | "general"
  | "editor"
  | "themes"
  | "shortcuts"
  | "models"
  | "agents"
  | "backup"
  | "about";

export const BACKUP_SEARCH_TERMS = [
  "backup",
  "import",
  "export",
  "restore",
  "importar",
  "exportar",
  "restaurar",
  "copia de seguranca",
  "ssh",
  "criptografar",
  "encrypt",
  "configuracoes",
  "settings",
];

export async function openSettingsWindow(tab?: SettingsTab): Promise<void> {
  await invoke("open_settings_window", { tab: tab ?? null });
}
