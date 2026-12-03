import { installWebBridge, prepareWebApplication } from './bridge';
import { EntryShell } from './entry-shell';
import { WebEnvironmentError, browserHelp, checkPlaybackEnvironment } from './browser-support';

document.body.classList.add('web-app');
document.getElementById('quit')!.hidden = true;
async function boot() {
  let shell: EntryShell | undefined;
  let failure: { message: string; environment?: WebEnvironmentError } | undefined;
  const downloads = new URLSearchParams(location.search).get('page') === 'downloads';
  if (downloads) shell = new EntryShell();
  const entry = document.querySelector<HTMLAnchorElement>('.startup-download')!;
  entry.onclick = (event) => {
    event.preventDefault();
    shell ??= new EntryShell();
    shell.show('downloads');
    if (failure) shell.fail(failure.message, failure.environment);
  };
  const status = (message: string) => {
    document.getElementById('status')!.textContent = message;
    shell?.update(message);
  };
  try {
    if (downloads) await shell!.resourcesRequested;
    if (!(await prepareWebApplication(status))) return;
    shell?.update('');
    // Opening downloads during startup also pauses before creating a resource worker.
    if (shell) await shell.resourcesRequested;
    checkPlaybackEnvironment();
    status('正在打开资料库…');
    await installWebBridge();
    await import('../app/startup');
  } catch (error) {
    const message = String(error).replace(/^Error: /, '');
    const environment = error instanceof WebEnvironmentError ? error : undefined;
    failure = { message: error instanceof Error ? error.message : message, environment };
    document.body.dataset.state = 'failed';
    document.getElementById('startup-heading')!.textContent = environment?.title ?? '暂时无法启动';
    status(failure.message);
    document.querySelector('.startup-bottom > p')!.textContent = environment
      ? '换用支持的浏览器或打开方式后，再访问上面的链接。'
      : '处理上面的提示后，可以重试。';
    if (environment) {
      document.body.dataset.browserHelp = '';
      document.querySelector('.startup-kicker')!.textContent = 'BROWSER SUPPORT';
      document.getElementById('startup-details')!.before(browserHelp(environment));
    }
    shell?.fail(failure.message, environment);
    const retry = document.getElementById('retry')!;
    retry.hidden = false;
    retry.textContent = environment ? '重新检查' : '重试';
    retry.onclick = () => location.reload();
  }
}
void boot();
