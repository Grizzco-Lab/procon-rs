/**
 * The Studio's Sound toggle: the lab's sound (`[video] audio_input`) played
 * live in this page, off until clicked, since a browser needs a gesture.
 *
 * `/ws/sound` sends the 10 ms chunks the lab reads, 48 kHz stereo s16le, and an
 * AudioWorklet plays them from a small ring: it starts once `START_MS` has come,
 * and drops back to that when more than `MOST_MS` waits, so a stall costs a
 * click, never a growing delay. It stays off while the desktop window plays the
 * same sound, unless the window is muted, so nothing plays twice.
 */
const liveSound = (() => {
  const RATE = 48000;

  const worklet = `
    const START_MS = 30;
    const MOST_MS = 100;
    class Sound extends AudioWorkletProcessor {
      constructor() {
        super();
        this.ring = new Float32Array(sampleRate * 2);
        this.write = 0;
        this.read = 0;
        this.playing = false;
        this.gaps = 0;
        this.sent = 0;
        this.port.onmessage = ({ data }) => this.add(new Int16Array(data));
      }
      /** Samples waiting: left and right count apart */
      get waiting() {
        return (this.write - this.read + this.ring.length) % this.ring.length;
      }
      ms(samples) {
        return (samples / 2 / sampleRate) * 1000;
      }
      add(samples) {
        for (const sample of samples) {
          this.ring[this.write] = sample / 32768;
          this.write = (this.write + 1) % this.ring.length;
        }
        if (this.ms(this.waiting) > MOST_MS) {
          const keep = Math.round((START_MS / 1000) * sampleRate) * 2;
          this.read = (this.write - keep + this.ring.length) % this.ring.length;
          this.gaps++;
        }
      }
      process(_, [output]) {
        const [left, right] = output;
        const wanted = left.length * 2;
        if (!this.playing && this.ms(this.waiting) >= START_MS) this.playing = true;
        if (this.playing && this.waiting < wanted) {
          this.playing = false;
          this.gaps++;
        }
        if (this.playing) {
          for (let i = 0; i < left.length; i++) {
            left[i] = this.ring[this.read];
            right[i] = this.ring[this.read + 1];
            this.read = (this.read + 2) % this.ring.length;
          }
        }
        if (currentFrame - this.sent >= sampleRate) {
          this.sent = currentFrame;
          this.port.postMessage({ waitingMs: this.ms(this.waiting), gaps: this.gaps });
        }
        return true;
      }
    }
    registerProcessor("live-sound", Sound);
  `;

  const state = { context: null, node: null, socket: null, heard: null };
  let on = false;
  let shown = "";

  const button = () => document.getElementById("sound-toggle");

  /** Stop playing and let go of the socket and the audio device */
  function stop() {
    on = false;
    state.socket?.close();
    state.context?.close();
    state.socket = state.context = state.node = state.heard = null;
    button().setAttribute("aria-pressed", "false");
  }

  async function start() {
    on = true;
    button().setAttribute("aria-pressed", "true");
    const context = new AudioContext({
      sampleRate: RATE,
      latencyHint: "interactive",
    });
    state.context = context;
    const url = URL.createObjectURL(
      new Blob([worklet], { type: "text/javascript" }),
    );
    try {
      await context.audioWorklet.addModule(url);
    } finally {
      URL.revokeObjectURL(url);
    }
    // Clicked off meanwhile
    if (state.context !== context) return;
    const node = new AudioWorkletNode(context, "live-sound", {
      outputChannelCount: [2],
    });
    node.port.onmessage = ({ data }) => (state.heard = data);
    node.connect(context.destination);
    state.node = node;
    const scheme = location.protocol === "https:" ? "wss" : "ws";
    const socket = new WebSocket(`${scheme}://${location.host}/ws/sound`);
    socket.binaryType = "arraybuffer";
    socket.onmessage = ({ data }) => node.port.postMessage(data, [data]);
    // The lab restarted or went away: the toggle says it is off
    socket.onclose = () => {
      if (state.socket === socket) stop();
    };
    state.socket = socket;
  }

  button().addEventListener("click", () => {
    if (on) stop();
    else start().catch(stop);
  });

  /**
   * From each status: the toggle shows while the lab has a sound input, and
   * waits while the desktop window plays it
   */
  function render(status) {
    const toggle = button();
    const input = status.video?.audio_input;
    const inWindow =
      status.window?.running &&
      status.window.command.includes("--sound") &&
      !status.window_muted;
    if (on && (inWindow || !input)) stop();
    toggle.hidden = !input;
    toggle.disabled = Boolean(inWindow) || !status.video?.audio_live;
    const title = inWindow
      ? t("sound.inWindow")
      : !status.video?.audio_live
        ? t("sound.silent", { input: input ?? "" })
        : state.heard
          ? t("sound.playing", {
              ms: Math.round(state.heard.waitingMs),
              gaps: state.heard.gaps,
            })
          : t("sound.title");
    if (title !== shown) {
      toggle.title = title;
      shown = title;
    }
  }

  return { render, state };
})();
