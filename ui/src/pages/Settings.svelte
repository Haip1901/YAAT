<script lang="ts">
  import { tr, locale } from '../lib/i18n.svelte';
  import { app } from '../lib/store.svelte';
  import { onMount } from 'svelte';
  import { api, errText } from '../lib/api';
  import type { ToolsStatus } from '../lib/types';
  import { ACCENTS } from '../lib/theme';

  let adbPath = $state(app.config.adbPath ?? '');
  let updating = $state(false);
  let tools = $state<ToolsStatus | null>(null);
  let toolsBusy = $state(false);
  let updChecking = $state(false);
  async function checkNow() {
    updChecking = true;
    await app.checkUpdate(true);
    updChecking = false;
  }

  onMount(() => {
    api.toolsStatus().then((t) => (tools = t)).catch(() => {});
    app.checkFirewall();
  });

  async function updateTools() {
    toolsBusy = true;
    try {
      const o = await api.toolsUpdate(true);
      tools = await api.toolsStatus();
      await app.refreshAdb();
      await app.refreshDevices();
      app.toast('ok', tr(o.message));
    } catch (e) {
      app.toast('error', errText(e));
    } finally {
      toolsBusy = false;
    }
  }

  async function toggleAuto(v: boolean) {
    await app.saveConfig({ autoPlatformTools: v });
    await app.refreshAdb();
    if (v) updateTools();
  }

  async function saveAdb() {
    await app.saveConfig({ adbPath: adbPath.trim() || null });
    await app.refreshAdb();
    await app.refreshDevices();
    app.toast(app.adb?.ok ? 'ok' : 'error', app.adb?.ok ? tr('Đã tìm thấy adb') : (app.adb?.error ?? tr('Không tìm thấy adb')));
  }

  async function updateList() {
    updating = true;
    try {
      const o = await api.uadUpdate();
      app.uadCount = o.count;
      app.toast('ok', o.updated ? tr('Đã cập nhật: {count} gói', { count: o.count }) : tr('Danh sách đã là bản mới nhất'));
    } catch (e) {
      app.toast('error', errText(e));
    } finally {
      updating = false;
    }
  }

  async function clearIcons() {
    await api.clearIconCache();
    app.toast('ok', tr('Đã xoá cache icon. Mở lại trang Ứng dụng để tải lại.'));
  }
</script>

{#snippet toggle(label: string, desc: string, checked: boolean, onchange: (v: boolean) => void)}
  <label class="flex cursor-pointer items-start justify-between gap-4 py-3">
    <span><span class="font-medium">{label}</span><br /><span class="text-[13px] text-muted">{desc}</span></span>
    <input type="checkbox" {checked} onchange={(e) => onchange(e.currentTarget.checked)} class="mt-1" />
  </label>
{/snippet}

<div class="selectable mx-auto h-full max-w-3xl space-y-4 overflow-y-auto px-5 py-4">
  <section class="card p-5">
    <h2 class="mb-3 text-[15px] font-semibold">ADB</h2>
    <div class="mb-2 text-[13px] {app.adb?.ok ? 'text-safe' : 'text-danger'}">
      {#if app.adb?.ok}{tr('Đang dùng:')} <span class="font-mono">{app.adb.path}</span><br /><span class="text-muted">{app.adb.version}</span>
      {:else}{app.adb?.error ?? tr('Đang kiểm tra…')}{/if}
    </div>
    <div class="flex gap-2">
      <input class="input flex-1" placeholder={tr('Đường dẫn adb.exe hoặc thư mục platform-tools (để trống = tự tìm)')} bind:value={adbPath} />
      <button class="btn btn-primary" onclick={saveAdb}>{tr('Lưu')}</button>
    </div>
    <p class="mt-2 text-xs text-muted">{tr('Thứ tự tự tìm: bản app tự tải → đường dẫn bạn nhập → cạnh app → ANDROID_HOME → PATH.')}</p>
    <div class="mt-4 border-t border-border pt-3">
      <label class="flex cursor-pointer items-start justify-between gap-4">
        <span><span class="font-medium">{tr('Tự tải và cập nhật platform-tools mới nhất')}</span><br /><span class="text-[13px] text-muted">{tr('App giữ riêng một bản adb chính hãng của Google và ưu tiên dùng nó, nên không dính adb cũ lẫn lộn gây lỗi kết nối. Kiểm tra khi mở app, tối đa 12 giờ một lần.')}</span></span>
        <input type="checkbox" class="mt-1" checked={app.config.autoPlatformTools} onchange={(e) => toggleAuto(e.currentTarget.checked)} />
      </label>
      <div class="mt-2 flex flex-wrap items-center gap-2 text-[13px] text-muted">
        <span>{tools?.installed ? tr('Đã cài') : tr('Chưa tải')}{tools?.checkedAt ? tr(' · kiểm tra lần cuối {time}', { time: new Date(tools.checkedAt * 1000).toLocaleString(locale()) }) : ''}</span>
        <span class="flex-1"></span>
        <button class="btn" disabled={toolsBusy} onclick={updateTools}>{toolsBusy ? tr('Đang kiểm tra…') : tr('Cập nhật ngay')}</button>
      </div>
      {#if tools}<p class="selectable mt-1 truncate font-mono text-xs text-muted">{tools.managedPath}</p>{/if}
    </div>
    {#if app.firewall?.supported}
      <div class="mt-4 flex items-start justify-between gap-4 border-t border-border pt-3">
        <div>
          <div class="font-medium">{tr('Tường lửa Windows')}</div>
          <div class="text-[13px] {app.firewall.ok ? 'text-safe' : 'text-expert'}">
            {app.firewall.ok ? tr('App và adb đã được cho phép qua tường lửa.') : tr('App hoặc adb đang bị chặn hoặc chưa có luật cho phép.')}
          </div>
          {#if !app.firewall.ok}
            <details class="mt-1 text-xs text-muted">
              <summary class="cursor-pointer">{tr('Chi tiết kỹ thuật')}</summary>
              {#each app.firewall.programs as p}
                <div class="mt-1 break-all font-mono">{p.path}<br />{tr('vào:')} {p.allowIn ? tr('cho phép') : tr('chưa')} · ra: {p.allowOut ? tr('cho phép') : tr('chưa')} {tr('· chặn:')} {p.blocked ? tr('CÓ') : tr('không')}{p.detail ? ` · ${p.detail}` : ''}</div>
              {/each}
            </details>
          {/if}
          <div class="text-xs text-muted">{tr('Không tắt tường lửa. Chỉ gỡ luật chặn của app/adb và thêm luật cho phép (mọi loại mạng). Cần quyền quản trị 1 lần.')}</div>
        </div>
        <button class="btn {app.firewall.ok ? '' : 'btn-primary'}" disabled={app.firewallBusy} onclick={() => app.fixFirewall()}>{app.firewallBusy ? tr('Đang sửa…') : app.firewall.ok ? tr('Áp dụng lại') : tr('Sửa tường lửa')}</button>
      </div>
    {/if}
    {#if app.adb?.tooOld}<p class="mt-2 text-[13px] text-expert">{tr('Phiên bản này quá cũ cho ghép nối Wi-Fi. Cần adb 1.0.40 trở lên.')}</p>{/if}
    <div class="mt-4 flex items-center justify-between gap-4 border-t border-border pt-3">
      <div>
        <div class="font-medium">{tr('Cổng adb server riêng của app')}</div>
        <div class="text-[13px] text-muted">{tr('App chạy adb server riêng để không đụng 3uTools, Mi Flash… (0 = dùng cổng mặc định 5037). Muốn dùng lệnh adb ở cmd cùng server này:')} <code>set ANDROID_ADB_SERVER_PORT={app.config.adbServerPort || 5037}</code></div>
      </div>
      <input class="input w-28" type="number" min="0" max="65535" value={app.config.adbServerPort}
        onchange={async (e) => { await app.saveConfig({ adbServerPort: Math.min(65535, Math.max(0, +e.currentTarget.value || 0)) }); await app.refreshAdb(); await app.refreshDevices(); }} />
    </div>
  </section>

  <section class="card divide-y divide-border px-5">
    <div class="py-3">
      <div class="font-medium">{tr('Giao diện')}</div>
      <div class="mt-2 flex gap-2">
        {#each [['system', tr('Theo hệ thống')], ['light', tr('Sáng')], ['dark', tr('Tối')]] as const as [v, l] (v)}
          <button class="btn {app.config.theme === v ? 'btn-primary' : ''}" onclick={() => app.saveConfig({ theme: v })}>{l}</button>
        {/each}
      </div>
    </div>
    <div class="py-3">
      <div class="font-medium">{tr('Ngôn ngữ')}</div>
      <div class="mt-2 flex gap-2">
        {#each [['auto', tr('Tự động')], ['vi', 'Tiếng Việt'], ['en', 'English']] as const as [v, l] (v)}
          <button class="btn {app.config.language === v ? 'btn-primary' : ''}" onclick={() => app.saveConfig({ language: v })}>{l}</button>
        {/each}
      </div>
      <div class="mt-1 text-[13px] text-muted">{tr('Một số thông báo từ hệ thống có thể vẫn hiện tiếng Việt.')}</div>
    </div>
    <div class="py-3">
      <div class="font-medium">{tr('Màu nhấn')}</div>
      <div class="mt-2 flex flex-wrap items-center gap-2">
        <button class="btn {app.config.accent === '' ? 'btn-primary' : ''}" onclick={() => app.saveConfig({ accent: '' })}>{tr('Mặc định')}</button>
        <button class="btn {app.config.accent === 'system' ? 'btn-primary' : ''}" onclick={() => app.saveConfig({ accent: 'system' })}>{tr('Theo màu Windows')}</button>
        {#each ACCENTS as c (c)}
          <button class="h-7 w-7 rounded-full border-2 {app.config.accent === c ? 'border-text' : 'border-transparent'}" style="background:{c}" aria-label={c} onclick={() => app.saveConfig({ accent: c })}></button>
        {/each}
        <label class="flex items-center gap-1.5 text-[13px] text-muted">{tr('Màu tuỳ chọn')}
          <input type="color" value={/^#[0-9a-f]{6}$/i.test(app.config.accent) ? app.config.accent : '#0b8f6a'} onchange={(e) => app.saveConfig({ accent: e.currentTarget.value })} />
        </label>
      </div>
    </div>
    {@render toggle(tr('Monet (màu giao diện hoà theo màu nhấn)'), tr('Nền, thẻ và viền được pha nhẹ màu nhấn, giống Material You.'), app.config.monet, (v) => app.saveConfig({ monet: v }))}
    {@render toggle(tr('Tự sao lưu trước khi gỡ/tắt'), tr('Tạo backup tự động mỗi lần gỡ hoặc tắt ứng dụng.'), app.config.autoBackupBeforeChange, (v) => app.saveConfig({ autoBackupBeforeChange: v }))}
    {@render toggle(tr('Tải icon ứng dụng'), tr('Lấy tên và icon từ điện thoại qua helper (cần helper.dex).'), app.config.fetchIcons, (v) => app.saveConfig({ fetchIcons: v }))}
    {@render toggle(tr('Tự cập nhật danh sách UAD-ng khi mở app'), tr('Tải danh sách đánh giá độ an toàn mới nhất từ GitHub.'), app.config.autoUpdateLists, (v) => app.saveConfig({ autoUpdateLists: v }))}
    <div class="flex items-center justify-between gap-4 py-3">
      <div><div class="font-medium">{tr('ID người dùng Android')}</div><div class="text-[13px] text-muted">{tr('Mặc định 0 (chủ máy). Đổi nếu dùng profile phụ / Work profile.')}</div></div>
      <input class="input w-20" type="number" min="0" value={app.config.userId} onchange={(e) => app.saveConfig({ userId: Math.max(0, +e.currentTarget.value || 0) })} />
    </div>
    <div class="flex items-center justify-between gap-4 py-3">
      <div><div class="font-medium">{tr('Cổng tcpip')}</div><div class="text-[13px] text-muted">{tr('Dùng khi bật Wi-Fi ADB bằng cáp.')}</div></div>
      <input class="input w-24" type="number" min="1024" max="65535" value={app.config.tcpipPort} onchange={(e) => app.saveConfig({ tcpipPort: Math.min(65535, Math.max(1024, +e.currentTarget.value || 5555)) })} />
    </div>
  </section>

  <section class="card p-5">
    <div class="flex items-start justify-between gap-4">
      <div>
        <h2 class="text-[15px] font-semibold">YAAT <span class="font-mono text-[13px] font-normal text-muted">v{app.version}</span></h2>
        <div class="text-[13px] text-muted">Yet Another Android Toolkit</div>
      </div>
      <div class="flex flex-wrap justify-end gap-2">
        <button class="btn" onclick={() => api.openUrl('https://github.com/Haip1901/YAAT').catch((e) => app.toast('error', errText(e)))}>GitHub</button>
        <button class="btn" disabled={updChecking} onclick={checkNow}>{updChecking ? tr('Đang kiểm tra…') : tr('Kiểm tra cập nhật')}</button>
      </div>
    </div>
    {#if app.update?.available}
      <div class="mt-3 flex items-center justify-between gap-3 rounded-lg bg-accent-soft p-3 text-[13px] text-accent">
        <span>{tr('Có bản mới: v{latest}', { latest: app.update.latest ?? '' })}</span>
        <button class="btn btn-primary" disabled={app.updateBusy} onclick={() => app.installUpdate()}>{app.updateBusy ? tr('Đang tải…') : app.update.assetUrl ? tr('Cập nhật ngay') : tr('Mở trang tải')}</button>
      </div>
    {/if}
    <div class="mt-2 divide-y divide-border">
      {@render toggle(tr('Tự kiểm tra bản mới khi mở app'), tr('Hỏi GitHub (Haip1901/YAAT) xem có bản mới không, nếu có sẽ hiện thông báo để bạn bấm cập nhật.'), app.config.autoAppUpdate, (v) => app.saveConfig({ autoAppUpdate: v }))}
    </div>
    <div class="mt-3 space-y-1 border-t border-border pt-3 text-[13px] text-muted">
      <div>{tr('Tác giả')}: <button class="text-accent hover:underline" onclick={() => api.openUrl('https://github.com/Haip1901').catch(() => {})}>Haip1901</button></div>
      <div>{tr('Dùng dữ liệu và công cụ từ: Universal Android Debloater Next Generation (GPL-3.0), scrcpy (Genymobile), Android platform-tools (Google).')}</div>
      <div>{tr('Giấy phép: GPL-3.0')}</div>
    </div>
  </section>

  <section class="card p-5">
    <h2 class="mb-1 text-[15px] font-semibold">{tr('Dữ liệu')}</h2>
    <p class="mb-3 text-[13px] text-muted">{tr('Danh sách UAD-ng hiện có {uadCount} gói. Dữ liệu theo giấy phép GPL-3.0 của Universal Android Debloater Next Generation.', { uadCount: app.uadCount })}</p>
    <div class="flex flex-wrap gap-2">
      <button class="btn" disabled={updating} onclick={updateList}>{updating ? tr('Đang cập nhật…') : tr('Cập nhật danh sách ngay')}</button>
      <button class="btn" onclick={clearIcons}>{tr('Xoá cache icon')}</button>
    </div>
    {#if app.adb && !app.adb.helperAvailable}
      <p class="mt-3 rounded-lg bg-expert-soft p-3 text-[13px] text-expert">{tr('Bản build này chưa kèm helper.dex nên icon hiển thị dạng chữ cái. Xem')} <code>helper/README.md</code> {tr('để bật icon thật.')}</p>
    {/if}
  </section>
</div>
