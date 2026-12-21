import { describe, expect, it } from 'vitest';
import { canPickFolder, isDesktopMain, remoteHost } from './platform';

describe('platform', () => {
  it('names the server of a window unless it is this machine', () => {
    expect(remoteHost({ hostname: 'photos.example', host: 'photos.example:8443' })).toBe('photos.example:8443');
    expect(remoteHost({ hostname: '127.0.0.1', host: '127.0.0.1:8787' })).toBeNull();
    expect(remoteHost({ hostname: 'LOCALHOST', host: 'localhost:8787' })).toBeNull();
    expect(remoteHost({ hostname: '[::1]', host: '[::1]:8787' })).toBeNull();
  });

  it('offers native commands only in the desktop main window', () => {
    // vitest runs outside Tauri, like a browser.
    expect(isDesktopMain()).toBe(false);
    expect(canPickFolder()).toBe(false);
  });
});
