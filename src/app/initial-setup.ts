import { appInvoke, isWeb } from './platform';
import { resourceRequest } from './resource-api';
import { ResourceSourcePicker, type SourceStatus } from './resource-source';
import { musicSettings, saveMusicSettings } from './home-music-source';
import './initial-setup.css';

export async function initialSetup(): Promise<void> {
  const status = await resourceRequest<SourceStatus>('/api/status');
  const loading = document.querySelector<HTMLElement>('.startup-loading')!;
  const form = document.createElement('form');
  form.className = 'initial-setup';
  form.setAttribute('aria-labelledby', 'setup-heading');
  form.innerHTML = `<p class="startup-kicker">WELCOME TO ARKREADER</p><h1 id="setup-heading">准备你的剧情档案</h1><p class="setup-intro">选择资源来源和阅读偏好，然后开始准备。</p><div class="setup-source"></div><div class="setup-preferences"><label>博士称呼<input id="setup-nickname" maxlength="40" autocomplete="off" placeholder="博士"></label><label class="setup-music"><input id="setup-music" type="checkbox">播放主页音乐</label></div><p class="setup-scope">常用界面和操作音效已内置。首次准备会获取游戏字体、剧情索引、封面和公共资源，已下载内容会复用；章节画面与声音按需加载。</p><p class="setup-error" role="alert"></p><div class="setup-actions"><button type="button" id="setup-quit">退出</button><button type="submit" id="setup-start">开始准备</button></div>`;
  const picker = new ResourceSourcePicker(status.resourceSource, status.historicalResources);
  form.querySelector('.setup-source')!.append(picker.root);
  const nickname = form.querySelector<HTMLInputElement>('#setup-nickname')!;
  try {
    nickname.value = localStorage.getItem('arkreader.nickname') ?? '博士';
  } catch {
    nickname.value = '博士';
  }
  const music = form.querySelector<HTMLInputElement>('#setup-music')!;
  music.checked = musicSettings().enabled;
  const quit = form.querySelector<HTMLButtonElement>('#setup-quit')!;
  quit.hidden = isWeb;
  quit.onclick = () => void appInvoke('app_quit');
  const button = form.querySelector<HTMLButtonElement>('#setup-start')!;
  loading.hidden = true;
  document.body.dataset.state = 'configuring';
  loading.before(form);
  try {
    await new Promise<void>((resolve) => {
      form.onsubmit = (event) => {
        event.preventDefault();
        if (button.disabled) return;
        button.disabled = true;
        picker.disabled = true;
        form.querySelector('.setup-error')!.textContent = '';
        void (async () => {
          localStorage.setItem('arkreader.nickname', nickname.value.trim() || '博士');
          saveMusicSettings({ ...musicSettings(), enabled: music.checked });
          await resourceRequest('/api/initial-setup', {
            source: picker.value,
            historicalResources: picker.historicalResources,
          });
          resolve();
        })().catch((error) => {
          form.querySelector('.setup-error')!.textContent = String(error).replace(/^Error: /, '');
          button.disabled = false;
          picker.disabled = false;
        });
      };
    });
  } finally {
    form.remove();
    loading.hidden = false;
  }
}
