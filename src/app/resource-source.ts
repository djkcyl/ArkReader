import { appInvoke, isWeb } from './platform';
import { resourceRequest } from './resource-api';
import './resource-source.css';

export type ResourceSource = 'official' | 'prts';
interface SourceVersion {
  clientVersion: string;
  resourceVersion: string;
  checkedAt: number;
}
export interface SourceStatus {
  resourceSource: ResourceSource;
  version?: string;
  clientVersion?: string;
  historicalResources?: boolean;
  historicalResourceError?: string | null;
  historicalResourceNotice?: string | null;
  resourceUpdate?: { state: string };
}
let pickerId = 0;

/** Shared live comparison for first-time setup and subsequent source changes. */
export class ResourceSourcePicker {
  readonly root = document.createElement('fieldset');
  private radios: HTMLInputElement[] = [];
  private history = document.createElement('input');
  constructor(current: ResourceSource, historical = false) {
    const name = `resource-source-${++pickerId}`;
    this.root.className = 'resource-source-picker';
    this.root.innerHTML = '<legend>资源来源</legend><div class="resource-source-options"></div>';
    const options = this.root.querySelector('div')!;
    for (const [source, label, description] of [
      ['official', '官方', '直接从官方服务器获取资源'],
      ['prts', 'PRTS', '使用 PRTS 已完成归档的资源'],
    ] as const) {
      const card = document.createElement('label');
      card.className = 'resource-source-card';
      card.innerHTML = `<div class="resource-source-title"><input type="radio" name="${name}" value="${source}"><strong>${label}</strong></div><p>${description}</p><div class="resource-source-version" aria-live="polite">正在查询版本…</div><button type="button" class="source-version-refresh">刷新版本</button>`;
      const radio = card.querySelector('input')!;
      radio.checked = source === current;
      radio.disabled = isWeb && source === 'official';
      this.radios.push(radio);
      options.append(card);
      const version = card.querySelector<HTMLElement>('.resource-source-version')!;
      const refresh = card.querySelector('button')!;
      const load = async () => {
        refresh.disabled = true;
        version.textContent = '正在查询版本…';
        try {
          const data = await resourceRequest<SourceVersion>(
            '/api/resource-versions/' + source,
            undefined,
            AbortSignal.timeout(28000),
          );
          version.replaceChildren();
          for (const text of [`客户端 ${data.clientVersion}`, `资源 ${data.resourceVersion}`]) {
            const line = document.createElement('span');
            line.textContent = text;
            version.append(line);
          }
          version.title = `查询时间：${new Date(data.checkedAt * 1000).toLocaleString()}`;
        } catch (error) {
          version.textContent =
            isWeb && source === 'official' ? '浏览器未能取得官方版本' : '版本查询失败，可重试';
          version.title = String(error).replace(/^Error: /, '');
        } finally {
          refresh.disabled = false;
        }
      };
      refresh.onclick = (event) => {
        event.preventDefault();
        void load();
      };
      void load();
    }
    if (isWeb) {
      const note = document.createElement('p');
      note.className = 'resource-source-support';
      note.textContent = '网页版使用 PRTS；官方源可在客户端中选择。';
      this.root.append(note);
    }
    const history = document.createElement('label');
    history.className = 'resource-history-option';
    this.history.type = 'checkbox';
    this.history.checked = historical;
    history.append(document.createTextNode('使用 PRTS 历史归档补齐缺失剧情和资源'), this.history);
    const scope = document.createElement('p');
    scope.className = 'resource-source-support';
    scope.textContent = '优先使用当前资源；缺失内容按最新可用归档补齐，原始包按需下载。';
    this.root.append(history, scope);
  }
  get value(): ResourceSource {
    return this.radios.find((radio) => radio.checked)!.value as ResourceSource;
  }
  get historicalResources(): boolean {
    return this.history.checked;
  }
  set disabled(value: boolean) {
    this.history.disabled = value;
    for (const radio of this.radios)
      radio.disabled = value || (isWeb && radio.value === 'official');
  }
}

export function mountResourceSource(parent: Element): void {
  const details = document.createElement('details');
  details.className = 'resource-source';
  details.open = !document.body.classList.contains('startup-page');
  details.innerHTML =
    '<summary>资源来源</summary><p class="resource-source-current"></p><form><button type="submit" disabled>应用并重新加载</button><p role="status"></p></form>';
  parent.append(details);
  const form = details.querySelector('form')!;
  const button = form.querySelector('button')!;
  const message = form.querySelector('p')!;
  let picker: ResourceSourcePicker | undefined,
    current: ResourceSource,
    currentHistorical = false,
    failedHistory = false,
    availableUpdate = false,
    running = false,
    loading = false;
  const sync = () => {
    button.disabled =
      running ||
      !picker ||
      (picker.value === current &&
        picker.historicalResources === currentHistorical &&
        !failedHistory &&
        !availableUpdate);
    if (picker) picker.disabled = running;
  };
  const load = async () => {
    if (loading || picker) return;
    loading = true;
    try {
      const status = await resourceRequest<SourceStatus>('/api/status');
      current = status.resourceSource;
      details.querySelector('summary')!.textContent =
        `资源来源 · ${current === 'official' ? '官方' : 'PRTS'}`;
      details.querySelector('.resource-source-current')!.textContent = status.version
        ? `当前使用：客户端 ${status.clientVersion} · 资源 ${status.version}`
        : '';
      currentHistorical = status.historicalResources === true;
      failedHistory = !!status.historicalResourceError;
      availableUpdate = status.resourceUpdate?.state === 'available';
      if (status.historicalResourceError)
        message.textContent = `历史补齐未完成：${status.historicalResourceError}。可重新加载后再试。`;
      else if (status.historicalResourceNotice)
        message.textContent = status.historicalResourceNotice;
      picker = new ResourceSourcePicker(current, currentHistorical);
      form.prepend(picker.root);
      picker.root.onchange = sync;
      sync();
    } catch (error) {
      message.textContent = String(error).replace(/^Error: /, '');
    } finally {
      loading = false;
    }
  };
  details.addEventListener('toggle', () => {
    if (details.open) void load();
  });
  const versionChanged = (event: Event) => {
    if (!details.isConnected) {
      document.removeEventListener('arkreader-resource-version', versionChanged);
      return;
    }
    availableUpdate = (event as CustomEvent).detail?.state === 'available';
    sync();
  };
  document.addEventListener('arkreader-resource-version', versionChanged);
  form.onsubmit = (event) => {
    event.preventDefault();
    if (button.disabled || !picker) return;
    running = true;
    const chosen = picker.value;
    const historicalResources = picker.historicalResources;
    sync();
    message.textContent = '';
    void resourceRequest('/api/resource-source', { source: chosen, historicalResources })
      .then(async () => {
        current = chosen;
        currentHistorical = historicalResources;
        failedHistory = false;
        details.querySelector('summary')!.textContent =
          `资源来源 · ${current === 'official' ? '官方' : 'PRTS'}`;
        details.querySelector('.resource-source-current')!.textContent = '';
        if (document.getElementById('startup-root'))
          document.dispatchEvent(new Event('arkreader-resource-source-changed'));
        else if (isWeb) location.reload();
        else await appInvoke('app_retry');
      })
      .catch((error) => {
        message.textContent = String(error).replace(/^Error: /, '');
      })
      .finally(() => {
        running = false;
        sync();
      });
  };
}
