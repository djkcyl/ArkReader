import { flowLineFragment as fragment } from '../player/ui-flow-line';
import { loadImage, releaseRasterImage } from '../player/asset-load';
import { CatalogAnimationLoop } from './catalog-rendering';
export interface FlowMaterial {
  values: Record<string, number | number[]>;
  textures: Record<
    string,
    { image: { url: string }; settings: { m_FilterMode: number; m_WrapU: number; m_WrapV: number } }
  >;
}
type Matrix = [number, number, number, number, number, number];
interface Flow {
  matrix: Matrix;
  size: [number, number];
  color: number[];
  material: FlowMaterial;
}
const flows = new WeakMap<HTMLElement, Flow>();
export function flowSlot(flow: Flow): HTMLElement {
  const node = document.createElement('span');
  node.dataset.nativeFlow = '';
  flows.set(node, flow);
  return node;
}

const vertex = `#version 300 es
precision highp float;in vec2 position;in vec2 texcoord;uniform vec4 tint;out vec2 uv;out vec4 vertexColor;
void main(){gl_Position=vec4(position,0.,1.);uv=texcoord;vertexColor=tint;}`;

export class NativeCatalogFlow {
  readonly canvas = document.createElement('canvas');
  private gl: WebGL2RenderingContext;
  private program: WebGLProgram;
  private buffer: WebGLBuffer;
  private textures = new Map<string, WebGLTexture>();
  private uniforms = new Map<string, { location: WebGLUniformLocation; size: number }>();
  private white: WebGLTexture;
  private loop = new CatalogAnimationLoop(
    (now) => this.draw(now),
    () => this.dirty,
  );
  private born = performance.now();
  private root: HTMLElement;
  private dirty = true;
  private slots: { flow: Flow; vertices: Float32Array; color: number[] }[] = [];
  private invalidate = () => {
    this.dirty = true;
    this.start();
  };
  private observer = new MutationObserver(this.invalidate);
  constructor(
    private stage: HTMLElement,
    private visible: () => boolean,
  ) {
    this.root = stage;
    this.canvas.className = 'native-catalog-effects';
    const gl = this.canvas.getContext('webgl2', {
      alpha: true,
      premultipliedAlpha: true,
      antialias: false,
    });
    if (!gl) throw Error('原版目录需要 WebGL 2 图形支持');
    this.gl = gl;
    const compile = (kind: number, source: string) => {
      const shader = gl.createShader(kind)!;
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS))
        throw Error(gl.getShaderInfoLog(shader) ?? '曲谱流光着色器编译失败');
      return shader;
    };
    const program = (this.program = gl.createProgram()!);
    const vs = compile(gl.VERTEX_SHADER, vertex),
      fs = compile(gl.FRAGMENT_SHADER, fragment);
    gl.attachShader(program, vs);
    gl.attachShader(program, fs);
    gl.linkProgram(program);
    gl.deleteShader(vs);
    gl.deleteShader(fs);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw Error('曲谱流光着色器连接失败');
    for (let i = 0; i < gl.getProgramParameter(program, gl.ACTIVE_UNIFORMS); i++) {
      const info = gl.getActiveUniform(program, i)!;
      this.uniforms.set(info.name, {
        location: gl.getUniformLocation(program, info.name)!,
        size: info.type === gl.FLOAT_VEC4 ? 4 : info.type === gl.FLOAT_VEC2 ? 2 : 1,
      });
    }
    this.buffer = gl.createBuffer()!;
    this.white = gl.createTexture()!;
    gl.bindTexture(gl.TEXTURE_2D, this.white);
    gl.texImage2D(
      gl.TEXTURE_2D,
      0,
      gl.RGBA,
      1,
      1,
      0,
      gl.RGBA,
      gl.UNSIGNED_BYTE,
      new Uint8Array([255, 255, 255, 255]),
    );
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
  }
  attach(root: HTMLElement, before: HTMLElement, retainPrevious: boolean): void {
    if (retainPrevious && this.canvas.isConnected && this.canvas.parentElement !== root) {
      // Copy immediately after drawing: the WebGL drawing buffer is transient.
      this.stop();
      this.draw(performance.now());
      const snapshot = document.createElement('canvas');
      snapshot.className = this.canvas.className;
      snapshot.width = this.canvas.width;
      snapshot.height = this.canvas.height;
      snapshot.getContext('2d')!.drawImage(this.canvas, 0, 0);
      this.canvas.before(snapshot);
    }
    this.observer.disconnect();
    this.root.removeEventListener('scroll', this.invalidate, true);
    this.root = root;
    this.root.addEventListener('scroll', this.invalidate, true);
    this.observer.observe(root, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ['style', 'class', 'hidden'],
    });
    this.dirty = true;
    root.insertBefore(this.canvas, before);
  }
  async load(materials: FlowMaterial[], signal?: AbortSignal): Promise<void> {
    for (const material of materials)
      for (const {
        image: { url },
        settings,
      } of Object.values(material.textures)) {
        if (this.textures.has(url)) continue;
        const image = await loadImage(url, signal);
        const gl = this.gl,
          texture = gl.createTexture()!;
        gl.bindTexture(gl.TEXTURE_2D, texture);
        gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, 1);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, image);
        releaseRasterImage(image);
        gl.texParameteri(
          gl.TEXTURE_2D,
          gl.TEXTURE_MIN_FILTER,
          settings.m_FilterMode === 0 ? gl.NEAREST : gl.LINEAR,
        );
        gl.texParameteri(
          gl.TEXTURE_2D,
          gl.TEXTURE_MAG_FILTER,
          settings.m_FilterMode === 0 ? gl.NEAREST : gl.LINEAR,
        );
        const wrap = (mode: number) =>
          mode === 1 ? gl.CLAMP_TO_EDGE : mode === 2 ? gl.MIRRORED_REPEAT : gl.REPEAT;
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, wrap(settings.m_WrapU));
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, wrap(settings.m_WrapV));
        this.textures.set(url, texture);
      }
  }
  private uniform(name: string, value: number | number[]): void {
    const u = this.uniforms.get(name);
    if (!u) return;
    const values = Array.isArray(value) ? value : [value];
    if (u.size === 4) this.gl.uniform4fv(u.location, values.slice(0, 4));
    else if (u.size === 2) this.gl.uniform2fv(u.location, values.slice(0, 2));
    else this.gl.uniform1f(u.location, values[0]);
  }
  start(): void {
    this.loop.start();
  }
  stop(): void {
    this.loop.stop();
  }
  private draw = (now: number): boolean => {
    if (!this.visible()) return false;
    const gl = this.gl,
      w = this.stage.offsetWidth,
      h = this.stage.offsetHeight;
    if (!w || !h) return false;
    if (this.canvas.width !== w || this.canvas.height !== h) {
      this.canvas.width = w;
      this.canvas.height = h;
      this.dirty = true;
    }
    gl.viewport(0, 0, w, h);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.useProgram(this.program);
    gl.enable(gl.BLEND);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.buffer);
    const position = gl.getAttribLocation(this.program, 'position'),
      texcoord = gl.getAttribLocation(this.program, 'texcoord');
    gl.enableVertexAttribArray(position);
    gl.vertexAttribPointer(position, 2, gl.FLOAT, false, 16, 0);
    gl.enableVertexAttribArray(texcoord);
    gl.vertexAttribPointer(texcoord, 2, gl.FLOAT, false, 16, 8);
    this.uniform('time', (now - this.born) / 1000);
    if (this.dirty) this.updateGeometry(w, h);
    for (const { flow, vertices, color } of this.slots) {
      gl.bufferData(gl.ARRAY_BUFFER, vertices, gl.DYNAMIC_DRAW);
      for (const [key, value] of Object.entries(flow.material.values)) this.uniform(key, value);
      this.uniform('tint', color);
      for (const [index, key] of ['_BaseTex', '_MaskTex'].entries()) {
        const texture = flow.material.textures[key]?.image.url;
        gl.activeTexture(gl.TEXTURE0 + index);
        gl.bindTexture(
          gl.TEXTURE_2D,
          texture ? (this.textures.get(texture) ?? this.white) : this.white,
        );
        const uniform = this.uniforms.get(key);
        if (uniform) gl.uniform1i(uniform.location, index);
      }
      gl.blendFuncSeparate(
        gl.SRC_ALPHA,
        flow.material.values._Dst === 1 ? gl.ONE : gl.ONE_MINUS_SRC_ALPHA,
        gl.ONE,
        gl.ONE_MINUS_SRC_ALPHA,
      );
      gl.drawArrays(gl.TRIANGLES, 0, 6);
    }
    return this.slots.length > 0;
  };
  private updateGeometry(w: number, h: number): void {
    this.dirty = false;
    this.slots = [];
    const parents = new Map<HTMLElement, { matrix: DOMMatrix; alpha: number }>();
    const world = (node: HTMLElement | null): { matrix: DOMMatrix; alpha: number } => {
      if (!node || node === this.root || node === this.stage)
        return { matrix: new DOMMatrix(), alpha: 1 };
      const cached = parents.get(node);
      if (cached) return cached;
      const parent = world(node.offsetParent as HTMLElement | null),
        style = getComputedStyle(node),
        origin = style.transformOrigin.split(' ').map(parseFloat);
      const local = new DOMMatrix()
        .translate(node.offsetLeft, node.offsetTop)
        .translate(origin[0], origin[1])
        .multiply(style.transform === 'none' ? new DOMMatrix() : new DOMMatrix(style.transform))
        .translate(-origin[0], -origin[1])
        .translate(-node.scrollLeft + node.clientLeft, -node.scrollTop + node.clientTop);
      const result = {
        matrix: parent.matrix.multiply(local),
        alpha:
          parent.alpha *
          (style.visibility === 'hidden' || style.display === 'none' ? 0 : Number(style.opacity)),
      };
      parents.set(node, result);
      return result;
    };
    for (const node of this.root.querySelectorAll<HTMLElement>('[data-native-flow]')) {
      const flow = flows.get(node);
      if (!flow) continue;
      const parent = world(node.parentElement);
      if (parent.alpha === 0) continue;
      const m = parent.matrix.multiply(new DOMMatrix(flow.matrix)),
        [width, height] = flow.size;
      const point = (px: number, py: number, u: number, v: number) => [
        (2 * (m.a * px + m.c * py + m.e)) / w - 1,
        1 - (2 * (m.b * px + m.d * py + m.f)) / h,
        u,
        v,
      ];
      const vertices = [
        ...point(0, 0, 0, 1),
        ...point(width, 0, 1, 1),
        ...point(0, height, 0, 0),
        ...point(0, height, 0, 0),
        ...point(width, 0, 1, 1),
        ...point(width, height, 1, 0),
      ];
      const color = [...flow.color];
      color[3] *= parent.alpha * Number(getComputedStyle(node).opacity);
      if (color[3] > 0) this.slots.push({ flow, vertices: new Float32Array(vertices), color });
    }
  }
  dispose(): void {
    this.stop();
    this.observer.disconnect();
    this.root.removeEventListener('scroll', this.invalidate, true);
    for (const texture of this.textures.values()) this.gl.deleteTexture(texture);
    this.gl.deleteTexture(this.white);
    this.gl.deleteBuffer(this.buffer);
    this.gl.deleteProgram(this.program);
    this.gl.getExtension('WEBGL_lose_context')?.loseContext();
    this.canvas.remove();
  }
}
