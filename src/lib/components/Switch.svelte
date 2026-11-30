<script lang="ts">
  /**
   * 切替スイッチ（丸い ON/OFF の表示部品）。設定画面の切替項目・タイトルバーの縦メニューで共用。
   * 表示のみ：操作の受付と支援技術向けの状態（checkbox・menuitemcheckbox 等）は呼出し側が担当。
   */
  let { on }: { on: boolean } = $props();
</script>

<span class="relative inline-flex flex-none items-center" aria-hidden="true">
  <span class="h-5 w-9 rounded-full ring-1 ring-border transition {on ? 'bg-accent' : 'bg-surface-muted'}"></span>
  <span
    data-grid-exempt
    class="absolute left-0.5 top-0.5 h-4 w-4 rounded-full bg-white shadow transition {on ? 'translate-x-4' : ''}"
  ></span>
</span>
