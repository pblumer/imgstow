// Walk-through of every screen in English and German (M7 step 6): each screen
// is opened in both languages, photographed for a person to look at, and
// checked for
// - message keys that show instead of a text,
// - English texts of the interface left in the German interface,
// - controls without a name (nothing a screen reader or a person could call).
// Server messages (job messages, problems of a scan) are English by design and
// not counted; errors carry a translated sentence first (i18n.localizedError).
import { expect, test, type Page } from '@playwright/test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { catalogs, en, type Locale, type MessageKey } from '../../../apps/web/src/lib/messages';
import { setUpLibrary, startServer, type Server } from '../support/server';

test.describe.configure({ mode: 'serial' });
test.setTimeout(180_000);

// Outside test-results, which Playwright empties on every run.
const SHOTS = process.env.IMGSTOW_WALKTHROUGH_DIR ?? join(fileURLToPath(new URL('../../..', import.meta.url)), 'target', 'walkthrough');

let server: Server;
let page: Page;
let locale: Locale = 'en';
const findings: { locale: Locale; screen: string; kind: string; text: string }[] = [];

/** The text of `key` in the current language, placeholders filled. */
function t(key: MessageKey, params: Record<string, string | number> = {}): string {
  return catalogs[locale][key].replace(/\{(\w+)\}/g, (m, name) => (name in params ? String(params[name]) : m));
}

/** The text in the current language whose English text is `english`. */
function tr(english: string): string {
  const keys = (Object.keys(en) as MessageKey[]).filter((k) => en[k] === english);
  if (keys.length === 0) throw new Error(`no message is «${english}»`);
  const texts = new Set(keys.map((k) => catalogs[locale][k]));
  if (texts.size > 1) throw new Error(`«${english}» has several translations: ${keys.join(', ')}`);
  return catalogs[locale][keys[0]!];
}

const exact = (s: string) => new RegExp(`^${s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`);

/** English texts that the German interface must not show: literal parts of
 * messages that differ in German, long enough not to be a name. */
const englishOnly: string[] = (() => {
  const german = Object.values(catalogs['de-CH']).join('\n');
  const parts = new Set<string>();
  for (const key of Object.keys(en) as MessageKey[]) {
    if (en[key] === catalogs['de-CH'][key]) continue;
    for (const part of en[key].split(/\{\w+\}/)) {
      const p = part.trim();
      if (p.length >= 14 && p.includes(' ') && !german.includes(p)) parts.add(p);
    }
  }
  return [...parts];
})();

async function check(screen: string) {
  await page.waitForTimeout(250);
  const dir = join(SHOTS, locale);
  mkdirSync(dir, { recursive: true });
  await page.screenshot({ path: join(dir, `${screen}.png`), fullPage: false });
  const text = await page.evaluate(() => document.body.innerText);
  for (const key of Object.keys(en)) {
    if (text.includes(key)) findings.push({ locale, screen, kind: 'key', text: key });
  }
  if (locale === 'de-CH') {
    for (const p of englishOnly) {
      if (text.includes(p)) findings.push({ locale, screen, kind: 'english', text: p });
    }
  }
  const unnamed = await page.evaluate(() => {
    const out: string[] = [];
    const visible = (el: Element) => {
      const r = (el as HTMLElement).getBoundingClientRect();
      return r.width > 0 && r.height > 0 && getComputedStyle(el).visibility !== 'hidden';
    };
    const name = (el: Element) => {
      const labelled = el.getAttribute('aria-labelledby');
      const byId = labelled
        ?.split(' ')
        .map((id) => document.getElementById(id)?.textContent ?? '')
        .join(' ');
      const id = el.getAttribute('id');
      const forLabel = id ? document.querySelector(`label[for="${CSS.escape(id)}"]`)?.textContent : '';
      return [
        el.getAttribute('aria-label'),
        byId,
        el.getAttribute('title'),
        forLabel,
        el.closest('label')?.textContent,
        el instanceof HTMLInputElement && ['button', 'submit'].includes(el.type) ? el.value : '',
        ['BUTTON', 'A', 'SUMMARY'].includes(el.tagName) ? el.textContent : '',
      ]
        .map((s) => (s ?? '').trim())
        .find((s) => s !== '');
    };
    for (const el of document.querySelectorAll(
      'button, a[href], input:not([type=hidden]), select, textarea, [role=button], [role=slider], [role=option], [role=tab]',
    )) {
      if (!visible(el) || name(el)) continue;
      out.push(el.outerHTML.slice(0, 160));
    }
    return out;
  });
  for (const html of unnamed) findings.push({ locale, screen, kind: 'unnamed', text: html });
}

async function useLocale(next: Locale) {
  locale = next;
  await page.evaluate((l) => {
    const key = 'imgstow.settings.v1';
    const settings = JSON.parse(localStorage.getItem(key) ?? '{}');
    localStorage.setItem(key, JSON.stringify({ ...settings, locale: l }));
  }, next);
  await page.reload();
  await expect(page.getByRole('button', { name: exact(tr('All media')) })).toBeVisible();
}

async function closeDialog() {
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog')).toHaveCount(0);
}

const grid = () => page.getByRole('listbox').first();

test.beforeAll(async ({ browser }) => {
  server = await startServer();
  page = await browser.newPage();
  await setUpLibrary(page, server);
});

test.afterAll(async () => {
  mkdirSync(SHOTS, { recursive: true });
  writeFileSync(join(SHOTS, 'findings.json'), `${JSON.stringify(findings, null, 2)}\n`);
  await page.close();
  await server.stop();
});

for (const lang of ['en', 'de-CH'] as const) {
  test(`every screen in ${lang}`, async () => {
    await useLocale(lang);
    const sidebar = page.getByRole('navigation', { name: tr('Library navigation') });

    await check('01-grid');

    await grid().getByRole('option').first().click();
    await check('02-details');

    await grid().getByRole('option', { name: /not-an-image/ }).first().dblclick();
    const viewer = page.getByRole('dialog', { name: tr('Viewer') });
    await expect(viewer).toBeVisible();
    // A file that is no picture: the viewer says so. By name, since the order
    // of files without a capture date depends on when Git wrote them.
    await expect(viewer.getByRole('img', { name: /not-an-image/ })).toContainText(t('grid.noPreview'));
    await check('03-viewer');
    await closeDialog();

    // The editor with a photo, then with a file that is no picture: it says
    // so in the language of the interface.
    for (const [file, screen] of [
      [/^(?!not-an-image).*\.jpe?g/i, '04-editor'],
      [/not-an-image/, '04-editor-unreadable'],
    ] as const) {
      await grid().getByRole('option', { name: file }).first().dblclick();
      await expect(viewer).toBeVisible();
      await viewer.getByRole('button', { name: t('viewer.edit'), exact: true }).click();
      const editor = page.getByRole('dialog').last();
      if (screen === '04-editor-unreadable') {
        const alert = editor.getByRole('alert');
        await expect(alert).toBeVisible();
        if (locale === 'de-CH') await expect(alert).toContainText('Meldung des Servers (englisch)');
        // Nothing of the photo before shows, and there is nothing to export.
        await expect(editor.locator('img')).toHaveCount(0);
        await expect(editor.getByRole('button', { name: t('editor.export') })).toBeDisabled();
      } else {
        await expect(editor.getByRole('status')).toHaveCount(0);
      }
      await check(screen);
      await page.getByRole('button', { name: tr('Close editor') }).click();
      await closeDialog().catch(() => {});
    }

    await sidebar.getByRole('button', { name: exact(tr('Map')) }).click();
    await check('05-map');
    await sidebar.getByRole('button', { name: exact(tr('Trash')) }).click();
    await check('06-trash');
    await sidebar.getByRole('button', { name: exact(tr('All media')) }).click();

    await sidebar.getByRole('button', { name: exact(tr('Duplicates')) }).click();
    await check('07-duplicates');
    await closeDialog();
    await sidebar.getByRole('button', { name: exact(tr('Similar photos')) }).click();
    await check('08-similar');
    await closeDialog();

    await page.getByRole('button', { name: tr('Settings'), exact: true }).click();
    const settings = page.getByRole('dialog', { name: tr('Settings') });
    await expect(settings).toBeVisible();
    // Open every section and photograph each one. The text checks see
    // everything open, also what is scrolled out of view.
    const sections = await settings.locator('summary').all();
    for (const summary of sections) await summary.click();
    await check('09-settings-0');
    for (const [i, summary] of sections.entries()) {
      await summary.evaluate((el) => el.scrollIntoView({ block: 'start' }));
      await check(`09-settings-${i + 1}`);
    }
    await closeDialog();

    await sidebar.getByRole('button', { name: tr('Add folder'), exact: true }).click();
    await check('10-add-folder');
    await closeDialog();
    await sidebar.getByRole('button', { name: tr('Add S3 storage') }).click();
    await check('11-add-s3');
    await closeDialog();
    await sidebar.getByRole('button', { name: t('sidebar.rules', { folder: 'media' }) }).click();
    await check('12-scan-rules');
    await closeDialog();
    await sidebar.getByRole('button', { name: tr('Import…') }).click();
    await check('13-import');
    await closeDialog();
    await sidebar.getByRole('button', { name: tr('Export…') }).click();
    await check('14-export');
    await closeDialog();

    await sidebar.getByRole('button', { name: tr('New album'), exact: true }).click();
    await check('15-new-album');
    await closeDialog();
    await sidebar.getByRole('button', { name: tr('New smart album') }).click();
    await check('16-new-smart-album');
    await closeDialog();

    await page.getByRole('button', { name: tr('Job history') }).click();
    await check('17-job-history');
    await closeDialog();

    // Without media tools the sidebar says what does not work and what to do.
    await page.route('**/api/v1/system', async (route) => {
      const response = await route.fetch();
      const system = await response.json();
      const tools = system.tools.map((tool: { name: string }) => ({ ...tool, available: false, version: null }));
      await route.fulfill({ response, json: { ...system, tools } });
    });
    await page.reload();
    const tools = page.getByRole('status').filter({ hasText: t('sidebar.tools') });
    await expect(tools).toContainText(t('sidebar.tool.vipsthumbnail'));
    await expect(tools).toContainText(t('sidebar.tool.ffmpeg'));
    await expect(tools).toContainText(t('sidebar.toolsHint'));
    await tools.scrollIntoViewIfNeeded();
    await check('18-tools-missing');
    await page.unroute('**/api/v1/system');
    await page.reload();
  });
}

test('no screen shows a message key, English in German, or an unnamed control', () => {
  expect(findings).toEqual([]);
});
