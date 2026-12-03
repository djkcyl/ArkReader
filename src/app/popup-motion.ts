import { cancelUiMotion, fadeDialog } from './ui-motion';

/** Keep the top-layer surface alive until its native fade has finished. */
export class PopupMotion {
  visible = false;
  private mounted = false;
  private revision = 0;
  constructor(
    private element: HTMLElement,
    private openSurface: () => void,
    private closeSurface: () => void,
    private changed: () => void = () => {},
  ) {}
  async show(): Promise<boolean> {
    const revision = ++this.revision;
    const entering = !this.mounted;
    this.visible = true;
    this.element.dataset.popupOpen = 'true';
    if (entering) {
      this.openSurface();
      this.mounted = true;
    }
    this.changed();
    const completed = await fadeDialog(this.element, true, entering ? 0 : undefined);
    return completed && revision === this.revision && this.visible;
  }
  async hide(immediate = false): Promise<void> {
    if (!this.mounted) return;
    const revision = ++this.revision;
    this.visible = false;
    if (immediate) cancelUiMotion(this.element);
    else if (!(await fadeDialog(this.element, false))) return;
    if (revision !== this.revision) return;
    this.closeSurface();
    this.mounted = false;
    delete this.element.dataset.popupOpen;
    cancelUiMotion(this.element);
    this.changed();
  }
}
