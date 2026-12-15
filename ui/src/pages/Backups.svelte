<script lang="ts">
  import { tr } from '../lib/i18n.svelte';
  import { onMount } from 'svelte';
  import { app } from '../lib/store.svelte';
  import { api, on, errText } from '../lib/api';
  import { fmtDate } from '../lib/utils';
  import type { BackupMeta, RestoreMode } from '../lib/types';
  import Icon from '../lib/Icon.svelte';
  import Modal from '../lib/Modal.svelte';

  let list = $state<BackupMeta[]>([]);
  let dir = $state('');
  let name = $state('');
  let busy = $state(false);
  let progress = $state<{ done: number; total: number } | null>(null);
  let restoring = $state<BackupMeta | null>(null);
  let mode = $state<RestoreMode>('bringback');
  let deleting = $state<BackupMeta | null>(null);
  let summary = $state<string | null>(null);

  async function reload() {
    list = await api.listBackups();
  }

  onMount(() => {
    reload().catch((e) => app.toast('error', errText(e)));
    api.backupsDir().then((d) => (dir = d)).catch(() => {});
    const off = on<{ done: number; total: number }>('action:progress', (p) => (progress = p));
    return () => off.then((f) => f());
  });

  async function create() {
    if (!app.serial) return;
    busy = true;
    try {
      await api.createBackup(app.serial, name);
      name = '';
      app.toast('ok', tr('Đã tạo backup'));
      await reload();
    } catch (e) {
      app.toast('error', errText(e));
    } finally {
      busy = false;
    }
  }

  async function restore() {
    if (!restoring || !app.serial) return;
    const b = restoring;
    restoring = null;
    busy = true;
    progress = null;
    try {
      const out = await api.restoreBackup(app.serial, b.id, mode);
      const ok = out.results.filter((r) => r.ok).length;
      summary =
        out.planned === 0
          ? tr('Máy đã khớp với bản backup, không cần thay đổi gì.')
          : tr('Đã thực hiện {ok}/{planned} thao tác.', { ok, planned: out.planned }) +
            (out.results.some((r) => !r.ok) ? tr(' Lỗi: {join}', { join: out.results.filter((r) => !r.ok).map((r) => r.package).slice(0, 8).join(', ') }) : '');
      await reload();
    } catch (e) {
      app.toast('error', errText(e));
    } finally {
      busy = false;
      progress = null;
    }
  }

  async function remove() {
    if (!deleting) return;
    const b = deleting;
    deleting = null;
    try {
      await api.deleteBackup(b.id);
      await reload();
    } catch (e) {
      app.toast('error', errText(e));
    }
  }
</script>

<div class="selectable mx-auto h-full max-w-4xl overflow-y-auto px-5 py-4">
  <section class="card mb-4 p-5">
    <h2 class="mb-1 text-[15px] font-semibold">{tr('Tạo backup trạng thái ứng dụng')}</h2>
    <p class="mb-3 text-[13px] text-muted">{tr('Lưu lại app nào đang bật, tắt hay đã gỡ để khôi phục sau (ví dụ sau khi reset máy). Không sao lưu dữ liệu ứng dụng.')}</p>
    <form class="flex gap-2" onsubmit={(e) => { e.preventDefault(); create(); }}>
      <input class="input flex-1" placeholder={tr('Tên backup (không bắt buộc)')} bind:value={name} />
      <button class="btn btn-primary" disabled={!app.serial || busy}><Icon name="archive" size={16} />{tr('Tạo backup')}</button>
    </form>
    {#if !app.serial}<p class="mt-2 text-[13px] text-muted">{tr('Hãy kết nối một thiết bị trước.')}</p>{/if}
  </section>

  {#if progress && busy}
    <div class="mb-4 rounded-xl border border-border bg-surface p-3 text-[13px]">{tr('Đang khôi phục… {done}/{total}', { done: progress.done, total: progress.total })}</div>
  {/if}

  <div class="mb-2 flex items-center justify-between">
    <h2 class="text-[15px] font-semibold">{tr('Danh sách backup ({length})', { length: list.length })}</h2>
    {#if dir}<span class="truncate font-mono text-[11px] text-muted" title={dir}>{dir}</span>{/if}
  </div>

  {#if list.length === 0}
    <div class="card p-8 text-center text-muted">{tr('Chưa có backup nào.')}</div>
  {:else}
    <ul class="space-y-2 pb-4">
      {#each list as b (b.id)}
        <li class="card flex flex-wrap items-center gap-3 px-4 py-3">
          <div class="min-w-0 flex-1">
            <div class="flex items-center gap-2">
              <span class="truncate font-medium">{b.name}</span>
              {#if b.auto}<span class="badge bg-unknown-soft text-unknown">{tr('Tự động')}</span>{/if}
            </div>
            <div class="text-xs text-muted">
              {fmtDate(b.createdAt)} · {b.model ?? b.serial} · {b.total} {tr('gói ·')} {b.removed} {tr('đã gỡ ·')} {b.disabled} {tr('đã tắt')}
            </div>
          </div>
          <button class="btn" disabled={!app.serial || busy} onclick={() => { mode = 'bringback'; restoring = b; }}><Icon name="undo" size={15} />{tr('Khôi phục')}</button>
          <button class="btn btn-ghost !px-2 text-muted" aria-label={tr('Xoá')} disabled={busy} onclick={() => (deleting = b)}><Icon name="trash" size={16} /></button>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<Modal open={!!restoring} title={tr('Khôi phục từ “{name}”', { name: restoring?.name ?? '' })} onclose={() => (restoring = null)}>
  <div class="space-y-2 text-[13px]">
    <label class="flex cursor-pointer gap-2 rounded-lg border border-border p-3 {mode === 'bringback' ? 'border-accent bg-accent-soft' : ''}">
      <input type="radio" name="mode" value="bringback" bind:group={mode} class="mt-0.5" />
      <span><b>{tr('Chỉ đưa app trở lại')}</b> {tr('(khuyên dùng)')}<br /><span class="text-muted">{tr('Cài lại / bật lại các app đã có trong backup. Không gỡ thêm gì.')}</span></span>
    </label>
    <label class="flex cursor-pointer gap-2 rounded-lg border border-border p-3 {mode === 'exact' ? 'border-accent bg-accent-soft' : ''}">
      <input type="radio" name="mode" value="exact" bind:group={mode} class="mt-0.5" />
      <span><b>{tr('Khớp chính xác')}</b><br /><span class="text-muted">{tr('Đưa máy về đúng trạng thái trong backup, kể cả gỡ/tắt app đã được bật lại sau đó. Sẽ tự backup trước khi chạy.')}</span></span>
    </label>
  </div>
  {#snippet footer()}
    <button class="btn" onclick={() => (restoring = null)}>{tr('Huỷ')}</button>
    <button class="btn btn-primary" onclick={restore}>{tr('Khôi phục')}</button>
  {/snippet}
</Modal>

<Modal open={!!deleting} title={tr('Xoá backup?')} onclose={() => (deleting = null)}>
  <p class="text-[13px]">{tr('Backup “{name}” sẽ bị xoá vĩnh viễn.', { name: deleting?.name ?? '' })}</p>
  {#snippet footer()}
    <button class="btn" onclick={() => (deleting = null)}>{tr('Huỷ')}</button>
    <button class="btn btn-danger" onclick={remove}>{tr('Xoá')}</button>
  {/snippet}
</Modal>

<Modal open={!!summary} title={tr('Kết quả')} onclose={() => (summary = null)}>
  <p class="text-[13px]">{summary}</p>
  {#snippet footer()}<button class="btn btn-primary" onclick={() => (summary = null)}>{tr('Đóng')}</button>{/snippet}
</Modal>
