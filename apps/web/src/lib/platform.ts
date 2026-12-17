// Desktop integration. In the Tauri window the native folder dialog is offered
// through a single IPC command; in a browser the user types the path.
import { invoke, isTauri } from '@tauri-apps/api/core';

export function canPickFolder(): boolean {
  return isTauri();
}

/** Opens the native folder dialog. Resolves to null when the user cancels. */
export async function pickFolder(): Promise<string | null> {
  if (!isTauri()) return null;
  const path = await invoke<string | null>('select_folder');
  return typeof path === 'string' && path.length > 0 ? path : null;
}
