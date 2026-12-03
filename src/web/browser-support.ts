import './browser-support.css';

type EnvironmentIssue = 'connection' | 'file' | 'unsupported' | 'restricted';
const messages: Record<EnvironmentIssue, string> = {
  connection: '当前打开方式不满足网页版的安全要求。',
  file: '直接打开本地 HTML 文件无法运行网页版。',
  unsupported: '当前浏览器环境缺少运行剧情播放器所需的功能。',
  restricted: '当前浏览器限制了剧情播放器所需的运行功能。',
};
export class WebEnvironmentError extends Error {
  constructor(
    readonly issue: EnvironmentIssue,
    readonly feature: string,
  ) {
    super(messages[issue]);
    this.name = 'WebEnvironmentError';
  }
  get title(): string {
    return this.issue === 'connection'
      ? '请使用安全连接'
      : this.issue === 'file'
        ? '请从网站打开'
        : '请更换浏览器打开';
  }
}

export function checkPlaybackEnvironment(): void {
  for (const [available, feature] of [
    [typeof AudioContext === 'function', 'Web Audio'],
    [typeof AudioWorkletNode === 'function', 'AudioWorklet 流式音频'],
    [typeof Worker === 'function', 'Web Worker'],
    [
      typeof WebAssembly === 'object' && typeof WebAssembly.instantiate === 'function',
      'WebAssembly',
    ],
  ] as const)
    if (!available) throw new WebEnvironmentError('unsupported', feature);
  try {
    if (!window.indexedDB) throw new WebEnvironmentError('unsupported', 'IndexedDB');
  } catch (error) {
    if (error instanceof WebEnvironmentError) throw error;
    throw new WebEnvironmentError('restricted', 'IndexedDB');
  }
}

function pageLink(): string {
  const url = new URL(location.href);
  if (!['http:', 'https:'].includes(url.protocol)) return 'https://ar.aunly.cn/';
  const loopback =
    url.hostname === 'localhost' ||
    url.hostname.endsWith('.localhost') ||
    /^127(?:\.\d{1,3}){3}$/.test(url.hostname) ||
    url.hostname === '[::1]';
  if (url.protocol === 'http:' && !loopback) url.protocol = 'https:';
  url.username = url.password = '';
  return url.href;
}

/** This help must work before fonts, game resources or the resource worker load. */
export function browserHelp(error: WebEnvironmentError): HTMLElement {
  const root = document.createElement('section');
  root.className = 'browser-help';
  root.setAttribute('aria-label', '浏览器问题解决方法');
  const apple = /iPhone|iPad|iPod|Macintosh/.test(navigator.userAgent);
  const browser = apple ? 'Safari 或 Chrome' : 'Chrome、Edge 或 Firefox';
  const heading = document.createElement('h2');
  heading.textContent = '可以这样打开';
  const steps = document.createElement('ol');
  let instructions = [
    '复制下面的完整链接。',
    `切换到${apple ? ' Safari（也可使用最新版 Chrome）' : `最新版 ${browser}`}，粘贴到地址栏打开。`,
  ];
  if (error.issue === 'connection')
    instructions = [
      '使用下方的 HTTPS 链接重新打开。',
      `如果仍无法进入，复制链接到独立的 ${browser} 中打开。`,
    ];
  else if (error.issue === 'file')
    instructions = [
      '将本地网页部署到 HTTPS 站点，或通过本机 localhost 服务访问。',
      '也可以复制下面的官网链接，直接使用在线版。',
    ];
  for (const text of instructions) {
    const item = document.createElement('li');
    item.textContent = text;
    steps.append(item);
  }
  const hint = document.createElement('p');
  hint.textContent =
    error.issue === 'connection'
      ? '如果是自行部署的网站，需要为站点启用 HTTPS；本机开发可使用 localhost。'
      : error.issue === 'file'
        ? '本地 HTML 文件与网站的运行环境不同，单纯刷新文件无法解决。'
        : '如果是在 QQ、微信等 App 内打开，请使用独立浏览器。已在独立浏览器中时，可尝试普通浏览窗口，或更新浏览器、系统后再试。';
  const row = document.createElement('div');
  row.className = 'browser-help-actions';
  const link = document.createElement('input');
  link.className = 'browser-help-link';
  link.type = 'text';
  link.readOnly = true;
  link.value = pageLink();
  link.setAttribute('aria-label', '完整页面链接');
  const copy = document.createElement('button');
  copy.type = 'button';
  copy.className = 'browser-help-copy';
  copy.textContent = '复制链接';
  const feedback = document.createElement('p');
  feedback.className = 'browser-help-feedback';
  feedback.setAttribute('role', 'status');
  copy.onclick = async () => {
    try {
      if (!navigator.clipboard?.writeText) throw Error('Clipboard unavailable');
      await navigator.clipboard.writeText(link.value);
      copy.textContent = '已复制';
      feedback.textContent = `请切换到 ${browser}，粘贴链接打开。`;
    } catch {
      link.focus({ preventScroll: true });
      link.select();
      feedback.textContent = '无法自动复制，请长按或选中上面的链接进行复制。';
    }
  };
  row.append(link, copy);
  root.append(heading, steps, hint, row, feedback);
  if (error.issue === 'connection' && link.value !== location.href) {
    const secure = document.createElement('a');
    secure.href = link.value;
    secure.textContent = '使用 HTTPS 重新打开';
    root.append(secure);
  }
  const details = document.createElement('details');
  const summary = document.createElement('summary');
  summary.textContent = '查看环境信息';
  const diagnostic = document.createElement('p');
  diagnostic.textContent = `${error.feature} · 连接 ${location.protocol.replace(':', '')} · 安全上下文：${isSecureContext ? '是' : '否'}`;
  details.append(summary, diagnostic);
  root.append(details);
  return root;
}
