// Desktop integration. Only the desktop's main window (the embedded local
// service) has native commands: the folder dialog and the list of servers
// (ADR 0059). Server windows show a server's web UI like a browser does.
import { invoke, isTauri } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';

/** The desktop's main window, with its native commands. */
export function isDesktopMain(): boolean {
  if (!isTauri()) return false;
  try {
    return getCurrentWindow().label === 'main';
  } catch {
    return false;
  }
}

export function canPickFolder(): boolean {
  return isDesktopMain();
}

/** Opens the native folder dialog. Resolves to null when the user cancels. */
export async function pickFolder(): Promise<string | null> {
  if (!isDesktopMain()) return null;
  const path = await invoke<string | null>('select_folder');
  return typeof path === 'string' && path.length > 0 ? path : null;
}

/** A server the desktop opens in a window of its own. */
export interface SavedServer {
  id: string;
  name: string;
  address: string;
}

export function listServers(): Promise<SavedServer[]> {
  return invoke<SavedServer[]>('list_servers');
}

/** Checks the server (it answers, is imgstow, offers our API) and saves it. */
export function addServer(name: string, address: string): Promise<SavedServer> {
  return invoke<SavedServer>('add_server', { name, address });
}

export function removeServer(id: string): Promise<void> {
  return invoke<void>('remove_server', { id });
}

export function openServer(id: string): Promise<void> {
  return invoke<void>('open_server', { id });
}

/** The host a page is served from when that is not this machine (loopback),
 * to show which server a window belongs to. */
export function remoteHost(location: { hostname: string; host: string }): string | null {
  const name = location.hostname.toLowerCase();
  const loopback = name === 'localhost' || name === '[::1]' || name === '::1' || /^127\.\d+\.\d+\.\d+$/.test(name);
  return loopback ? null : location.host;
}
