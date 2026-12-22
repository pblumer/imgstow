<script lang="ts">
  // Non-destructive photo editor (EDIT-01): a live preview rendered by the
  // server's edit engine, sliders with numeric input and reset, crop with
  // aspect ratios, tone curves, a live histogram, before/after, classic auto
  // tone, undo/redo and variants. Every committed change is a saved revision;
  // the original is never touched.
  import { tick, untrack } from 'svelte';
  import { ApiError, previewUrl } from '../lib/api';
  import type { CropRect, EditVariant } from '../lib/api-types';
  import { centredCrop, dragCrop, FULL, isFull, tidy, type Handle } from '../lib/crop';
  import { curvePath, placePoint } from '../lib/curve';
  import { histogram, histogramPath, imagePixels, type Histogram } from '../lib/histogram';
  import {
    autoTone,
    flip,
    neutralRecipe,
    normalize,
    rotate,
    sameRecipe,
    SLIDERS,
    sliderValue,
    STRAIGHTEN,
    withSlider,
    type Channel,
    type FullRecipe,
    type SliderSpec,
  } from '../lib/recipe';
  import type { MessageKey } from '../lib/messages';
  import { app } from '../lib/state.svelte';
  import EditorPresets from './EditorPresets.svelte';
  import Icon from './Icon.svelte';

  /** Longer edge of the live preview (ADR 0033: rendering time grows with the pixels). */
  const PREVIEW_EDGE = 1280;
  const ASPECTS: Record<string, number | null> = {
    free: null,
    original: 0,
    '1:1': 1,
    '4:3': 4 / 3,
    '3:4': 3 / 4,
    '3:2': 3 / 2,
    '2:3': 2 / 3,
    '16:9': 16 / 9,
  };

  // Videos have their own editor (VideoEditor).
  const asset = $derived(app.editor?.kind === 'video' ? null : app.editor);

  let root = $state<HTMLElement>();
  let variants = $state.raw<EditVariant[]>([]);
  let variant = $state.raw<EditVariant | null>(null);
  let draft = $state.raw<FullRecipe>(neutralRecipe());
  let previewSrc = $state<string | null>(null);
  let rendering = $state(false);
  let renderError = $state<string | null>(null);
  let before = $state(false);
  let cropping = $state(false);
  let aspect = $state('free');
  let hist = $state.raw<Histogram | null>(null);
  let channel = $state<Channel>('master');
  let natural = $state({ w: 0, h: 0 });
  let stageW = $state(0);
  let stageH = $state(0);
  let confirmDelete = $state(false);
  let returnFocus: HTMLElement | null = null;

  let controller: AbortController | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  /** Saves run one after another, each with the token of the previous answer. */
  let saving: Promise<void> = Promise.resolve();

  const canUndo = $derived(!!variant && variant.head > 0 && (variant.head > variant.oldest || variant.oldest === 1));
  const canRedo = $derived(!!variant && variant.head < variant.latest);
  const crop = $derived<CropRect>(draft.geometry.crop ?? FULL);
  /** The photo could not be rendered at all: there is nothing to export. */
  const unreadable = $derived(!previewSrc && !!renderError && !rendering);

  // Open: load the variants of the photo and render.
  $effect(() => {
    const current = asset;
    if (!current) return;
    returnFocus ??= document.activeElement as HTMLElement | null;
    root?.focus({ preventScroll: true });
    // Nothing of the photo edited before may show for this one, also not
    // when this one cannot be read.
    untrack(() => {
      if (previewSrc) URL.revokeObjectURL(previewSrc);
      previewSrc = null;
      hist = null;
      natural = { w: 0, h: 0 };
      renderError = null;
    });
    void load(current.id);
    return () => {
      controller?.abort();
      if (timer) clearTimeout(timer);
    };
  });

  async function load(id: string, keep?: string) {
    try {
      variants = await app.api.editVariants(id);
    } catch (err) {
      renderError = app.describeError(err);
      variants = [];
    }
    variant = variants.find((v) => v.id === keep) ?? variants[0] ?? null;
    draft = normalize(variant?.recipe);
    cropping = false;
    render();
    keepFocus();
  }

  function render() {
    if (!asset) return;
    const id = asset.id;
    const recipe = cropping ? { ...draft, geometry: { ...draft.geometry, crop: null } } : draft;
    if (timer) clearTimeout(timer);
    timer = setTimeout(async () => {
      controller?.abort();
      const own = new AbortController();
      controller = own;
      rendering = true;
      try {
        const blob = await app.api.editPreview(id, recipe, PREVIEW_EDGE, own.signal);
        if (own.signal.aborted) return;
        const old = previewSrc;
        previewSrc = URL.createObjectURL(blob);
        if (old) setTimeout(() => URL.revokeObjectURL(old), 1000);
        renderError = null;
      } catch (err) {
        if (!own.signal.aborted) renderError = app.describeError(err);
      } finally {
        if (controller === own) rendering = false;
      }
    }, 60);
  }

  function onPreviewLoad(event: Event) {
    const img = event.currentTarget as HTMLImageElement;
    natural = { w: img.naturalWidth, h: img.naturalHeight };
    const pixels = imagePixels(img);
    if (pixels) hist = histogram(pixels);
  }

  /** Shows a change at once (no revision yet). */
  function preview(next: FullRecipe) {
    draft = next;
    render();
  }

  /** Shows and saves a change as a new revision. */
  function commit(next: FullRecipe) {
    preview(next);
    const id = asset?.id;
    if (!id) return;
    saving = saving.then(async () => {
      const base = variant;
      if (base && sameRecipe(next, normalize(base.recipe))) return;
      if (!base && sameRecipe(next, neutralRecipe())) return;
      try {
        if (!base) {
          const created = await app.api.createEditVariant(id, app.t('editor.defaultName'), next);
          variants = [...variants, created];
          variant = created;
        } else {
          const saved = await app.api.saveEdit(base.id, base.revision, next);
          replace(saved);
        }
      } catch (err) {
        await failed(err, id);
      }
    });
  }

  function replace(saved: EditVariant) {
    variants = variants.map((v) => (v.id === saved.id ? saved : v));
    if (variant?.id === saved.id) variant = saved;
    keepFocus();
  }

  /** A button that disables itself (undo at the start, reset) drops the focus:
   * take it back so the keyboard (Escape, Ctrl+Z) keeps working. */
  function keepFocus() {
    void tick().then(() => {
      const active = document.activeElement as HTMLButtonElement | null;
      if (root && (!root.contains(active) || active?.disabled)) root.focus({ preventScroll: true });
    });
  }

  async function failed(err: unknown, id: string) {
    if (err instanceof ApiError && err.status === 409) {
      app.showNotice(app.t('editor.conflict'));
      await load(id, variant?.id);
    } else {
      app.showNotice(app.describeError(err));
    }
  }

  function step(kind: 'undo' | 'redo') {
    const id = asset?.id;
    if (!id) return;
    saving = saving.then(async () => {
      const base = variant;
      if (!base) return;
      try {
        const moved = await app.api.stepEdit(base.id, base.revision, kind);
        replace(moved);
        draft = normalize(moved.recipe);
        render();
      } catch (err) {
        await failed(err, id);
      }
    });
  }

  function chooseVariant(id: string) {
    variant = variants.find((v) => v.id === id) ?? variant;
    draft = normalize(variant?.recipe);
    confirmDelete = false;
    render();
  }

  function newVariant() {
    const id = asset?.id;
    if (!id) return;
    saving = saving.then(async () => {
      const names = new Set(variants.map((v) => v.name.toLowerCase()));
      let n = variants.length + 1;
      while (names.has(app.t('editor.variantName', { n }).toLowerCase())) n++;
      try {
        const created = await app.api.createEditVariant(id, app.t('editor.variantName', { n }), draft);
        variants = [...variants, created];
        variant = created;
      } catch (err) {
        await failed(err, id);
      }
    });
  }

  function deleteVariant() {
    const id = asset?.id;
    const target = variant;
    if (!id || !target) return;
    if (!confirmDelete) {
      confirmDelete = true;
      return;
    }
    confirmDelete = false;
    saving = saving.then(async () => {
      try {
        await app.api.deleteEditVariant(target.id, target.revision);
        await load(id);
      } catch (err) {
        await failed(err, id);
      }
    });
  }

  async function auto() {
    if (!asset) return;
    // The histogram of the unedited picture decides, so Auto is repeatable.
    const img = new Image();
    img.src = previewUrl(asset.id, 'original');
    try {
      await img.decode();
    } catch {
      return;
    }
    const pixels = imagePixels(img);
    if (pixels) commit(autoTone(draft, histogram(pixels).luminance));
  }

  function close() {
    if (cropping) {
      cropping = false;
      draft = normalize(variant?.recipe);
      render();
      return;
    }
    app.closeEditor();
    const target = returnFocus;
    returnFocus = null;
    target?.focus({ preventScroll: true });
  }

  function onKeydown(event: KeyboardEvent) {
    const target = event.target as HTMLElement;
    const typing = target.tagName === 'INPUT' && (target as HTMLInputElement).type !== 'range';
    if (event.key === 'Escape') {
      event.preventDefault();
      close();
    } else if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'z' && !typing) {
      event.preventDefault();
      step(event.shiftKey ? 'redo' : 'undo');
    } else if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'y' && !typing) {
      event.preventDefault();
      step('redo');
    } else if (event.key === '\\' && !typing) {
      event.preventDefault();
      before = true;
    }
  }

  function onKeyup(event: KeyboardEvent) {
    if (event.key === '\\') before = false;
  }

  // ------------------------------------------------------------ crop mode

  const fitted = $derived.by(() => {
    if (!natural.w || !stageW || !stageH) return { w: 0, h: 0 };
    const ar = natural.w / natural.h;
    return stageW / stageH > ar ? { w: stageH * ar, h: stageH } : { w: stageW, h: stageW / ar };
  });

  function startCrop() {
    cropping = true;
    render();
  }

  function finishCrop() {
    cropping = false;
    const rect = tidy(crop);
    commit({ ...draft, geometry: { ...draft.geometry, crop: isFull(rect) ? null : rect } });
  }

  function setAspect(name: string) {
    aspect = name;
    const value = aspectValue();
    if (value) draft = { ...draft, geometry: { ...draft.geometry, crop: centredCrop(value, natural.w / natural.h) } };
  }

  function aspectValue(): number | null {
    const v = ASPECTS[aspect] ?? null;
    if (v === 0) return natural.h ? natural.w / natural.h : null;
    return v;
  }

  let drag: { handle: Handle; x: number; y: number; start: CropRect } | null = null;

  function onCropDown(event: PointerEvent, handle: Handle) {
    event.preventDefault();
    event.stopPropagation();
    drag = { handle, x: event.clientX, y: event.clientY, start: crop };
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  }

  function onCropMove(event: PointerEvent) {
    if (!drag || !fitted.w) return;
    const dx = (event.clientX - drag.x) / fitted.w;
    const dy = (event.clientY - drag.y) / fitted.h;
    const next = dragCrop(drag.start, drag.handle, dx, dy, aspectValue(), natural.w / natural.h);
    draft = { ...draft, geometry: { ...draft.geometry, crop: next } };
  }

  // ---------------------------------------------------------------- curves

  const CURVE = 180;
  let curveDrag: number | null = null;
  let curveBox = $state<SVGSVGElement>();

  function curvePoint(event: PointerEvent): [number, number] {
    const rect = curveBox!.getBoundingClientRect();
    return [(event.clientX - rect.left) / rect.width, 1 - (event.clientY - rect.top) / rect.height];
  }

  function onCurveDown(event: PointerEvent, index: number | null) {
    event.preventDefault();
    const [x, y] = curvePoint(event);
    const [points, i] = placePoint(draft.curves[channel], index, x, y);
    if (i < 0) return;
    curveDrag = i;
    preview({ ...draft, curves: { ...draft.curves, [channel]: points } });
    curveBox?.setPointerCapture(event.pointerId);
  }

  function onCurveMove(event: PointerEvent) {
    if (curveDrag === null) return;
    const [x, y] = curvePoint(event);
    const [points] = placePoint(draft.curves[channel], curveDrag, x, y);
    preview({ ...draft, curves: { ...draft.curves, [channel]: points } });
  }

  function onCurveUp() {
    if (curveDrag === null) return;
    curveDrag = null;
    commit(draft);
  }

  function removePoint(index: number) {
    const points = draft.curves[channel].filter((_, i) => i !== index);
    commit({ ...draft, curves: { ...draft.curves, [channel]: points } });
  }

  // --------------------------------------------------------------- sliders

  function label(spec: SliderSpec): string {
    return app.t(`editor.${spec.section}.${spec.key}` as MessageKey);
  }

  function display(spec: SliderSpec): string {
    const v = sliderValue(draft, spec);
    const digits = spec.step < 0.1 ? 2 : spec.step < 1 ? 1 : 0;
    return v.toFixed(digits);
  }

  const histMax = $derived(hist ? Math.max(...hist.red, ...hist.green, ...hist.blue, 1) : 1);
</script>

{#snippet slider(spec: SliderSpec)}
  {@const id = `edit-${spec.section}-${spec.key}`}
  {@const value = sliderValue(draft, spec)}
  <div class="slider">
    <label for={id} ondblclick={() => commit(withSlider(draft, spec, 0))}>{label(spec)}</label>
    <input
      type="number"
      aria-label={app.t('editor.valueOf', { name: label(spec) })}
      min={spec.min}
      max={spec.max}
      step={spec.step}
      value={display(spec)}
      onchange={(e) => commit(withSlider(draft, spec, Number(e.currentTarget.value)))}
    />
    {#if spec.unit}<span class="unit">{spec.unit}</span>{/if}
    <button
      type="button"
      class="reset"
      aria-label={app.t('editor.resetOne', { name: label(spec) })}
      disabled={value === 0}
      onclick={() => commit(withSlider(draft, spec, 0))}
    >
      <Icon name="restore" size={14} />
    </button>
    <input
      {id}
      class="range"
      type="range"
      min={spec.min}
      max={spec.max}
      step={spec.step}
      {value}
      oninput={(e) => preview(withSlider(draft, spec, Number(e.currentTarget.value)))}
      onchange={() => commit(draft)}
    />
  </div>
{/snippet}

{#if asset}
  <div
    class="editor"
    bind:this={root}
    role="dialog"
    aria-modal="true"
    aria-label={app.t('editor.title', { name: asset.file_name })}
    tabindex="-1"
    onkeydown={onKeydown}
    onkeyup={onKeyup}
  >
    <header class="bar">
      <strong class="name">{asset.file_name}</strong>
      <div class="tools">
        <button class="icon-button" type="button" aria-label={app.t('editor.undo')} disabled={!canUndo} onclick={() => step('undo')}>
          <Icon name="undo" />
        </button>
        <button class="icon-button" type="button" aria-label={app.t('editor.redo')} disabled={!canRedo} onclick={() => step('redo')}>
          <Icon name="redo" />
        </button>
        <button
          class="button"
          type="button"
          aria-pressed={before}
          onclick={() => (before = !before)}
          title={app.t('editor.beforeHint')}
        >
          {app.t('editor.before')}
        </button>
        <button class="button" type="button" disabled={!variant?.edited} onclick={() => commit(neutralRecipe())}>
          {app.t('editor.resetAll')}
        </button>
        <button
          class="button primary"
          type="button"
          disabled={unreadable}
          title={unreadable ? (renderError ?? undefined) : undefined}
          onclick={() => app.exportPhotos([{ asset: asset!.id, variant: variant?.id ?? null }])}
        >
          {app.t('editor.export')}
        </button>
        <button class="icon-button" type="button" aria-label={app.t('editor.close')} onclick={close}>
          <Icon name="close" />
        </button>
      </div>
    </header>

    <div class="body">
      <div class="stage" bind:clientWidth={stageW} bind:clientHeight={stageH}>
        {#if before}
          <img class="picture" src={previewUrl(asset.id, 'original')} alt={app.t('editor.original', { name: asset.file_name })} />
        {:else if previewSrc}
          <div class="canvas" style:width="{fitted.w}px" style:height="{fitted.h}px">
            <img
              class="picture"
              src={previewSrc}
              alt={app.t('editor.result', { name: asset.file_name })}
              onload={onPreviewLoad}
              draggable="false"
            />
            {#if cropping}
              <div
                class="crop"
                role="presentation"
                style:left="{crop.x * 100}%"
                style:top="{crop.y * 100}%"
                style:width="{crop.width * 100}%"
                style:height="{crop.height * 100}%"
                onpointerdown={(e) => onCropDown(e, 'move')}
                onpointermove={onCropMove}
                onpointerup={() => (drag = null)}
              >
                {#each ['n', 's', 'e', 'w', 'ne', 'nw', 'se', 'sw'] as const as handle (handle)}
                  <span
                    class="handle {handle}"
                    role="presentation"
                    onpointerdown={(e) => onCropDown(e, handle)}
                    onpointermove={onCropMove}
                    onpointerup={() => (drag = null)}
                  ></span>
                {/each}
              </div>
            {/if}
          </div>
        {/if}
        {#if rendering}<span class="busy" role="status">{app.t('editor.rendering')}</span>{/if}
        {#if renderError}<p class="error" role="alert">{renderError}</p>{/if}
      </div>

      <aside class="panel" aria-label={app.t('editor.controls')}>
        <section class="variants">
          <label class="field">
            <span>{app.t('editor.variant')}</span>
            <select
              value={variant?.id ?? ''}
              disabled={variants.length === 0}
              onchange={(e) => chooseVariant(e.currentTarget.value)}
            >
              {#if variants.length === 0}<option value="">{app.t('editor.unedited')}</option>{/if}
              {#each variants as v (v.id)}<option value={v.id}>{v.name}</option>{/each}
            </select>
          </label>
          <div class="row">
            <button class="button" type="button" onclick={newVariant}>{app.t('editor.newVariant')}</button>
            <button class="button" type="button" disabled={!variant} onclick={deleteVariant}>
              {confirmDelete ? app.t('editor.deleteConfirm') : app.t('editor.deleteVariant')}
            </button>
          </div>
          {#if variant}
            <p class="muted">{app.t('editor.revision', { head: variant.head, latest: variant.latest })}</p>
          {/if}
        </section>

        <EditorPresets {draft} onapply={commit} />

        <section aria-label={app.t('editor.histogram')}>
          <svg class="histogram" viewBox="0 0 256 80" role="img" aria-label={app.t('editor.histogram')}>
            {#if hist}
              <path d={histogramPath(hist.red, histMax, 256, 80)} fill="rgb(230 60 60 / 0.45)" />
              <path d={histogramPath(hist.green, histMax, 256, 80)} fill="rgb(60 190 90 / 0.45)" />
              <path d={histogramPath(hist.blue, histMax, 256, 80)} fill="rgb(70 110 240 / 0.45)" />
            {/if}
          </svg>
        </section>

        <details open>
          <summary>{app.t('editor.geometry')}</summary>
          <div class="row">
            <button class="icon-button" type="button" aria-label={app.t('editor.rotateLeft')} onclick={() => commit(rotate(draft, false))}>
              <Icon name="rotate-left" />
            </button>
            <button class="icon-button" type="button" aria-label={app.t('editor.rotateRight')} onclick={() => commit(rotate(draft, true))}>
              <Icon name="rotate-right" />
            </button>
            <button class="icon-button" type="button" aria-label={app.t('editor.flipH')} onclick={() => commit(flip(draft, true))}>
              <Icon name="flip-h" />
            </button>
            <button class="icon-button" type="button" aria-label={app.t('editor.flipV')} onclick={() => commit(flip(draft, false))}>
              <Icon name="flip-v" />
            </button>
            {#if cropping}
              <button class="button primary" type="button" onclick={finishCrop}>{app.t('editor.cropDone')}</button>
            {:else}
              <button class="button" type="button" onclick={startCrop}>
                <Icon name="crop" size={16} />
                {app.t('editor.crop')}
              </button>
            {/if}
          </div>
          {#if cropping}
            <label class="field">
              <span>{app.t('editor.aspect')}</span>
              <select value={aspect} onchange={(e) => setAspect(e.currentTarget.value)}>
                {#each Object.keys(ASPECTS) as name (name)}
                  <option value={name}>{name === 'free' || name === 'original' ? app.t(`editor.aspect.${name}`) : name}</option>
                {/each}
              </select>
            </label>
            <button
              class="button"
              type="button"
              onclick={() => (draft = { ...draft, geometry: { ...draft.geometry, crop: null } })}
            >
              {app.t('editor.cropReset')}
            </button>
          {/if}
          {@render slider(STRAIGHTEN)}
        </details>

        <details open>
          <summary>{app.t('editor.light')}</summary>
          <button class="button" type="button" onclick={() => void auto()}>
            <Icon name="auto" size={16} />
            {app.t('editor.auto')}
          </button>
          {#each SLIDERS.light as spec (spec.key)}{@render slider(spec)}{/each}
        </details>

        <details open>
          <summary>{app.t('editor.color')}</summary>
          <label class="check">
            <input
              type="checkbox"
              checked={draft.color.black_and_white}
              onchange={(e) => commit({ ...draft, color: { ...draft.color, black_and_white: e.currentTarget.checked } })}
            />
            {app.t('editor.color.black_and_white')}
          </label>
          {#each SLIDERS.color as spec (spec.key)}{@render slider(spec)}{/each}
        </details>

        <details>
          <summary>{app.t('editor.curves')}</summary>
          <div class="row">
            <select aria-label={app.t('editor.channel')} bind:value={channel}>
              {#each ['master', 'red', 'green', 'blue'] as const as c (c)}
                <option value={c}>{app.t(`editor.channel.${c}`)}</option>
              {/each}
            </select>
            <button
              class="button"
              type="button"
              disabled={draft.curves[channel].length === 0}
              onclick={() => commit({ ...draft, curves: { ...draft.curves, [channel]: [] } })}
            >
              {app.t('editor.curveReset')}
            </button>
          </div>
          <svg
            class="curve"
            bind:this={curveBox}
            viewBox="0 0 {CURVE} {CURVE}"
            role="img"
            aria-label={app.t('editor.curveHint')}
            onpointerdown={(e) => onCurveDown(e, null)}
            onpointermove={onCurveMove}
            onpointerup={onCurveUp}
          >
            <path d="M0,{CURVE} L{CURVE},0" class="diagonal" />
            <path d={curvePath(draft.curves[channel], CURVE)} class="line {channel}" />
            {#each draft.curves[channel] as p, i (i)}
              <circle
                cx={p.x * CURVE}
                cy={(1 - p.y) * CURVE}
                r="5"
                role="presentation"
                onpointerdown={(e) => {
                  e.stopPropagation();
                  onCurveDown(e, i);
                }}
                ondblclick={() => removePoint(i)}
              />
            {/each}
          </svg>
        </details>

        <details>
          <summary>{app.t('editor.detail')}</summary>
          {#each SLIDERS.detail as spec (spec.key)}{@render slider(spec)}{/each}
        </details>
      </aside>
    </div>
  </div>
{/if}

<style>
  .editor {
    position: fixed;
    inset: 0;
    z-index: 50;
    display: grid;
    grid-template-rows: auto 1fr;
    background: var(--surface);
    color: var(--text);
    outline: none;
  }
  .bar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) var(--space-3);
    border-bottom: 1px solid var(--border);
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tools,
  .row {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    flex-wrap: wrap;
  }
  .body {
    display: grid;
    grid-template-columns: 1fr 320px;
    min-height: 0;
  }
  .stage {
    position: relative;
    display: grid;
    place-items: center;
    background: #111;
    min-height: 0;
    overflow: hidden;
  }
  .canvas {
    position: relative;
  }
  .canvas .picture {
    width: 100%;
    height: 100%;
    display: block;
  }
  .stage > .picture {
    max-width: 100%;
    max-height: 100%;
    object-fit: contain;
  }
  .busy {
    position: absolute;
    top: var(--space-2);
    left: var(--space-2);
    color: #ddd;
    font-size: 12px;
    background: rgb(0 0 0 / 0.5);
    padding: 2px 6px;
    border-radius: var(--radius-small);
  }
  .error {
    position: absolute;
    bottom: var(--space-3);
    color: #fff;
    background: rgb(160 30 30 / 0.85);
    padding: var(--space-1) var(--space-2);
    border-radius: var(--radius-small);
  }
  .crop {
    position: absolute;
    box-shadow: 0 0 0 9999px rgb(0 0 0 / 0.55);
    outline: 1px solid #fff;
    cursor: move;
    touch-action: none;
  }
  .handle {
    position: absolute;
    width: 14px;
    height: 14px;
    background: #fff;
    border-radius: 2px;
    transform: translate(-50%, -50%);
  }
  .n {
    left: 50%;
    top: 0;
    cursor: ns-resize;
  }
  .s {
    left: 50%;
    top: 100%;
    cursor: ns-resize;
  }
  .e {
    left: 100%;
    top: 50%;
    cursor: ew-resize;
  }
  .w {
    left: 0;
    top: 50%;
    cursor: ew-resize;
  }
  .ne {
    left: 100%;
    top: 0;
    cursor: nesw-resize;
  }
  .sw {
    left: 0;
    top: 100%;
    cursor: nesw-resize;
  }
  .nw {
    left: 0;
    top: 0;
    cursor: nwse-resize;
  }
  .se {
    left: 100%;
    top: 100%;
    cursor: nwse-resize;
  }
  .panel {
    overflow-y: auto;
    border-left: 1px solid var(--border);
    padding: var(--space-3);
    display: grid;
    align-content: start;
    gap: var(--space-3);
  }
  details > summary {
    font-weight: 600;
    cursor: pointer;
    margin-bottom: var(--space-2);
  }
  details {
    display: grid;
    gap: var(--space-2);
  }
  .slider {
    display: grid;
    grid-template-columns: 1fr 64px auto 24px;
    align-items: center;
    gap: 4px var(--space-1);
    margin-bottom: var(--space-2);
  }
  .slider label {
    cursor: default;
  }
  .slider input[type='number'] {
    width: 64px;
    font-variant-numeric: tabular-nums;
  }
  .unit {
    font-size: 12px;
    color: var(--muted);
  }
  .range {
    grid-column: 1 / -1;
    width: 100%;
  }
  .reset {
    border: 0;
    background: none;
    color: var(--muted);
    cursor: pointer;
    padding: 2px;
  }
  .reset:disabled {
    opacity: 0.3;
    cursor: default;
  }
  .histogram {
    width: 100%;
    height: 80px;
    background: var(--surface-2);
    border-radius: var(--radius-small);
  }
  .curve {
    width: 180px;
    height: 180px;
    background: var(--surface-2);
    border-radius: var(--radius-small);
    touch-action: none;
    cursor: crosshair;
  }
  .curve .diagonal {
    stroke: var(--border);
    fill: none;
  }
  .curve .line {
    stroke: var(--text);
    stroke-width: 2;
    fill: none;
  }
  .curve .line.red {
    stroke: #d33;
  }
  .curve .line.green {
    stroke: #2a2;
  }
  .curve .line.blue {
    stroke: #36d;
  }
  .curve circle {
    fill: var(--accent);
    stroke: #fff;
    cursor: grab;
  }
  .muted {
    color: var(--muted);
    font-size: 13px;
    margin: 0;
  }
  .field {
    display: grid;
    gap: 4px;
  }
  .check {
    display: flex;
    gap: var(--space-2);
    align-items: center;
  }
</style>
