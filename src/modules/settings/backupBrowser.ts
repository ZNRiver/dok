// Added for Dok. Licensed under Apache-2.0.
import {
  deleteBgImage,
  getBgImage,
  putBgImage,
} from "@/modules/theme/bgImageStore";
import { loadPreferences } from "./store";

const PREFERENCE_KEYS = [
  "dok.sidebar.width",
  "dok.sidebar.view",
  "dok.sidebar.collapsed",
  "dok.experimental.terminal-backend",
  "dok-ui-mini-window-geom",
];

export type BrowserBackup = {
  preferences: Record<string, string>;
  background: { id: string; mime: string; data: string } | null;
};

async function readBase64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).split(",", 2)[1] ?? "");
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });
}

export async function collectBrowserBackup(): Promise<BrowserBackup> {
  const preferences: Record<string, string> = {};
  for (const key of PREFERENCE_KEYS) {
    const value = localStorage.getItem(key);
    if (value !== null) preferences[key] = value;
  }
  const { backgroundImageId } = await loadPreferences();
  const blob = backgroundImageId ? await getBgImage(backgroundImageId) : null;
  const background =
    backgroundImageId && blob
      ? { id: backgroundImageId, mime: blob.type, data: await readBase64(blob) }
      : null;
  return { preferences, background };
}

export async function restoreBrowserBackup(
  backup: BrowserBackup,
): Promise<() => Promise<void>> {
  const preferences = PREFERENCE_KEYS.filter(
    (key) => backup.preferences[key] !== undefined,
  );
  const previous = preferences.map(
    (key) => [key, localStorage.getItem(key)] as const,
  );
  const image = backup.background;
  const oldImage = image && (await getBgImage(image.id));

  async function rollback() {
    for (const [key, value] of previous) {
      if (value === null) localStorage.removeItem(key);
      else localStorage.setItem(key, value);
    }
    if (image && oldImage) await putBgImage(image.id, oldImage);
    else if (image) await deleteBgImage(image.id);
  }

  try {
    if (image) {
      const binary = atob(image.data);
      const bytes = new Uint8Array(binary.length);
      for (let index = 0; index < binary.length; index++) {
        bytes[index] = binary.charCodeAt(index);
      }
      await putBgImage(image.id, new Blob([bytes], { type: image.mime }));
    }
    for (const key of preferences)
      localStorage.setItem(key, backup.preferences[key]);
  } catch (error) {
    await rollback();
    throw error;
  }
  return rollback;
}
