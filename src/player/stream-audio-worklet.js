/* Bounded PCM queue on the audio sample clock. No fetch or decoding in process(). */
class PcmSource extends AudioWorkletProcessor {
  static get parameterDescriptors() {
    return [
      {
        name: 'playbackRate',
        defaultValue: 1,
        minValue: 0.01,
        maxValue: 16,
        automationRate: 'a-rate',
      },
    ];
  }
  constructor({ processorOptions: o }) {
    super();
    this.options = o;
    this.pages = new Map();
    if (o.prefix) this.pages.set(0, o.prefix);
    delete o.prefix;
    this.requested = new Set();
    this.position = 0;
    this.started = false;
    this.ended = false;
    this.port.onmessage = ({ data: d }) => {
      if (d.type === 'page') {
        this.pages.set(d.index, d.values);
        this.requested.delete(d.index);
      }
      if (d.type === 'start') {
        this.position = d.offset;
        this.at = d.at;
        this.loop = d.loop;
        this.started = true;
      }
      if (d.type === 'stop') {
        this.ended = true;
        this.pages.clear();
        this.requested.clear();
      }
    };
  }
  need(index) {
    if (
      index < 0 ||
      index * this.options.page >= this.options.length ||
      this.pages.has(index) ||
      this.requested.has(index)
    )
      return;
    this.requested.add(index);
    this.port.postMessage({ type: 'need', index });
  }
  process(_inputs, outputs, parameters) {
    if (this.ended) return false;
    if (!this.started) return true;
    const o = this.options,
      out = outputs[0],
      count = out[0].length;
    for (let i = 0; i < count; i++) {
      if (currentTime + i / sampleRate < this.at) continue;
      if (this.position >= o.length) {
        if (this.loop) this.position %= o.length;
        else {
          this.ended = true;
          this.pages.clear();
          this.port.postMessage({ type: 'ended' });
          return false;
        }
      }
      const frame = Math.floor(this.position),
        page = Math.floor(frame / o.page),
        nextFrame = frame + 1 < o.length ? frame + 1 : this.loop ? 0 : frame,
        nextPage = Math.floor(nextFrame / o.page),
        fraction = this.position - frame;
      this.need(page);
      this.need(nextPage);
      this.need(page + 1);
      this.need(page + 2);
      if (this.loop && frame + o.page * 2 >= o.length) this.need(0);
      const a = this.pages.get(page),
        b = this.pages.get(nextPage);
      if (a && b) {
        for (let channel = 0; channel < out.length; channel++) {
          const x = a[(frame % o.page) * o.channels + channel] ?? 0,
            y = b[(nextFrame % o.page) * o.channels + channel] ?? x;
          out[channel][i] = x + (y - x) * fraction;
        }
      }
      this.position +=
        (o.rate / sampleRate) *
        parameters.playbackRate[parameters.playbackRate.length === 1 ? 0 : i];
    }
    const page = Math.floor(this.position / o.page);
    for (const index of this.pages.keys())
      if (index < page - 1 || index > page + 3) {
        if (!(this.loop && index === 0 && this.position + o.page * 3 >= o.length))
          this.pages.delete(index);
      }
    return true;
  }
}
registerProcessor('ark-pcm-source', PcmSource);
