/* 効果音と BGM。録音した素材は使わず、すべてその場で計算して鳴らす。
   効果音は最初に 1 回だけ波形を作っておき、同じ音が続いても機械的に聞こえないよう、毎回わずかに高さと強さを変える。 */
import { store } from './common.js';

const RATE = 44100;
let ctx = null, bus = null, tune = null, set = store.get('sound', { fx: 0.7, bgm: 0.4, off: false }), playing = new Set(), on = false;

/** 乱数で作る雑音。毎回同じ波形になるよう、種を決めておく */
const noise = (seed) => { let s = seed; return () => { s = (s * 48271) % 2147483647; return (s / 2147483647) * 2 - 1; }; };
/** 波形を 1 つ作る。f(t, i) が、その時刻の値 */
function wave(sec, f, gain = 1) {
  const n = Math.ceil(sec * RATE), a = new Float32Array(n);
  let peak = 1e-6;
  for (let i = 0; i < n; i++) { a[i] = f(i / RATE, i); peak = Math.max(peak, Math.abs(a[i])); }
  const tail = Math.min(n, Math.floor(RATE * 0.012));
  for (let i = 0; i < n; i++) a[i] = (a[i] / peak) * gain * (i > n - tail ? (n - i) / tail : 1);
  return a;
}
/** 帯域を絞った雑音。from → to へ、中心の高さが動く */
function brush(seed, from, to, sec, q) {
  const r = noise(seed); let lo = 0, band = 0;
  return (t) => { const fc = from * (to / from) ** Math.min(1, t / sec), k = 2 * Math.sin((Math.PI * Math.min(fc, 9000)) / RATE); lo += k * band; const hi = r() - lo - q * band; band += k * hi; return band; };
}
const env = (t, a, d) => (t < a ? t / a : Math.exp(-(t - a) / d));
/** 陶器のチップが当たる音。倍音にならない高さの、短く消える音を重ねる */
const CLAY = [[2350, 0.022, 1], [3720, 0.015, 0.7], [5480, 0.010, 0.45], [7900, 0.006, 0.25], [1180, 0.018, 0.35]];
const clack = (t, pitch = 1) => (t < 0 ? 0 : CLAY.reduce((s, [f, d, g]) => s + g * Math.sin(2 * Math.PI * f * pitch * t) * Math.exp(-t / d), 0) * Math.min(1, t / 0.0006));
/** 木の鍵盤をやわらかく叩く音 */
const mallet = (t, f) => (t < 0 ? 0 : (Math.sin(2 * Math.PI * f * t) * Math.exp(-t / 0.5) + 0.22 * Math.sin(2 * Math.PI * f * 3.93 * t) * Math.exp(-t / 0.07) + 0.12 * Math.sin(2 * Math.PI * f * 2 * t) * Math.exp(-t / 0.25)) * Math.min(1, t / 0.004));
const hz = (n) => 440 * 2 ** ((n - 69) / 12);

/** 効果音の作り方。gain は、同じ大きさに聞こえるように合わせた強さ */
export const RECIPE = {
  deal: () => { const b = brush(11, 900, 2300, 0.06, 0.7); return wave(0.11, (t) => b(t) * env(t, 0.012, 0.022), 0.26); },
  flip: () => { const b = brush(23, 1300, 2600, 0.04, 0.7), r = brush(5, 900, 700, 0.03, 0.7); return wave(0.13, (t) => b(t) * env(t, 0.006, 0.016) + (t > 0.045 ? 1.3 * r(t) * env(t - 0.045, 0.001, 0.012) : 0), 0.34); },
  fold: () => { const b = brush(37, 1500, 450, 0.14, 0.8); return wave(0.22, (t) => b(t) * env(t, 0.035, 0.05), 0.2); },
  check: () => { const r = brush(41, 420, 260, 0.03, 0.6), hit = (t, g) => (t < 0 ? 0 : g * (Math.sin(2 * Math.PI * (118 + 60 * Math.exp(-t / 0.012)) * t) * Math.exp(-t / 0.034))); return wave(0.32, (t) => hit(t, 1) + hit(t - 0.125, 0.8) + 0.5 * r(t) * (env(t, 0.001, 0.012) + (t > 0.125 ? 0.8 * env(t - 0.125, 0.001, 0.012) : 0)), 0.5); },
  chip: () => wave(0.12, (t) => clack(t) + 0.6 * clack(t - 0.021, 1.07), 0.3),
  bet: () => wave(0.26, (t) => clack(t) + 0.75 * clack(t - 0.034, 1.06) + 0.6 * clack(t - 0.071, 0.95) + 0.4 * clack(t - 0.118, 1.11), 0.34),
  gather: () => { const b = brush(53, 1600, 2600, 0.2, 0.9), at = [0, 0.03, 0.052, 0.081, 0.1, 0.134, 0.163, 0.21]; return wave(0.34, (t) => at.reduce((s, x, i) => s + (0.45 + 0.4 * Math.sin(i * 2.4) ** 2) * clack(t - x, 0.92 + 0.05 * ((i * 3) % 5)), 0) + 0.4 * b(t) * env(t, 0.05, 0.07), 0.3); },
  allin: () => { const at = Array.from({ length: 13 }, (_, i) => 0.5 * (i / 13) ** 1.25); return wave(0.95, (t) => at.reduce((s, x, i) => s + 0.55 * clack(t - x, 0.9 + 0.045 * ((i * 5) % 6)), 0) + 1.2 * Math.sin(2 * Math.PI * (72 + 26 * Math.exp(-t / 0.05)) * t) * env(t, 0.004, 0.2), 0.46); },
  turn: () => wave(0.7, (t) => mallet(t, hz(74)) + 0.75 * mallet(t - 0.085, hz(81)), 0.17),
  win: () => wave(1.7, (t) => [62, 69, 74, 78].reduce((s, n, i) => s + mallet(t - i * 0.082, hz(n)) * (0.8 + i * 0.07), 0), 0.3),
  end: () => wave(2.4, (t) => [[57, 0], [62, 0], [66, 0.09], [69, 0.18], [76, 0.3]].reduce((s, [n, x]) => s + mallet(t - x, hz(n)), 0), 0.32),
};

/** 部屋の響き。左右で違う雑音を、だんだん暗く消えるようにして作る */
function room(c, sec, decay) {
  const b = c.createBuffer(2, Math.ceil(sec * c.sampleRate), c.sampleRate);
  for (let ch = 0; ch < 2; ch++) {
    const r = noise(101 + ch * 60), a = b.getChannelData(ch); let y = 0;
    for (let i = 0; i < a.length; i++) { const t = i / c.sampleRate, k = 0.65 * Math.exp(-t / (decay * 1.2)) + 0.05; y += k * (r() - y); a[i] = y * Math.exp(-t / decay) * Math.min(1, t / 0.004); }
  }
  return b;
}

/** 音の通り道を組む。確認用に、録音用のコンテキストでも同じものを作れるようにしてある */
export function build(c) {
  const out = c.createDynamicsCompressor();
  out.threshold.value = -10; out.ratio.value = 6; out.attack.value = 0.002; out.release.value = 0.12;
  out.connect(c.destination);
  const fx = c.createGain(), wet = c.createGain(), conv = c.createConvolver();
  conv.buffer = room(c, 0.7, 0.13); wet.gain.value = 0.16;
  fx.connect(out); fx.connect(wet); wet.connect(conv); conv.connect(out);
  const bgm = c.createGain(), hall = c.createConvolver(), send = c.createGain(), dry = c.createGain();
  hall.buffer = room(c, 4.5, 1.25); send.gain.value = 0.55; dry.gain.value = 0.7;
  dry.connect(bgm); send.connect(hall); hall.connect(bgm); bgm.connect(out);
  const sounds = Object.fromEntries(Object.entries(RECIPE).map(([k, f]) => { const a = f(), b = c.createBuffer(1, a.length, RATE); b.copyToChannel(a, 0); return [k, b]; }));
  return { c, fx, bgm, into: (node) => { node.connect(dry); node.connect(send); }, sounds };
}

/** BGM の和音。ゆっくり入れ替わる 8 つの響きで、共通の音を多く残して、変わり目を目立たせない */
const CHORDS = [[38, 57, 61, 64, 66], [35, 57, 61, 62, 66], [31, 55, 59, 62, 66], [33, 57, 59, 62, 64], [30, 57, 61, 64, 66], [35, 54, 57, 62, 64], [28, 55, 59, 62, 66], [33, 55, 59, 61, 64]];
const SCALE = [66, 69, 71, 73, 74, 76, 78, 81, 83];
const BAR = 9;
/** 1 つの和音と、その間に置く数音を、時刻 at から鳴らす */
export function phrase(b, n, at, rnd = Math.random) {
  const { c } = b, chord = CHORDS[n % CHORDS.length], long = BAR + 4.5;
  const soft = c.createBiquadFilter(), level = c.createGain();
  soft.type = 'lowpass'; soft.Q.value = 0.3;
  soft.frequency.setValueAtTime(420, at); soft.frequency.linearRampToValueAtTime(1100 + rnd() * 400, at + long * 0.45); soft.frequency.linearRampToValueAtTime(380, at + long);
  level.gain.setValueAtTime(0, at); level.gain.linearRampToValueAtTime(1, at + 4.2); level.gain.setValueAtTime(1, at + BAR - 0.4); level.gain.linearRampToValueAtTime(0, at + long);
  soft.connect(level); b.into(level);
  chord.forEach((note, i) => {
    for (const [type, cents, g] of i ? [['triangle', -4, 0.046], ['triangle', 5, 0.046]] : [['sine', 0, 0.075]]) {
      const o = c.createOscillator(), v = c.createGain(), pan = c.createStereoPanner();
      o.type = type; o.frequency.value = hz(note); o.detune.value = cents + (rnd() - 0.5) * 3; v.gain.value = g; pan.pan.value = i ? (cents < 0 ? -0.5 : 0.5) * (0.4 + i * 0.12) : 0;
      o.connect(v); v.connect(pan); pan.connect(soft); o.start(at); o.stop(at + long + 0.1);
    }
  });
  // 旋律というより、間をおいて落ちる雫。半分くらいの小節は 1 音か 0 音
  const count = [0, 1, 1, 2, 2, 3][Math.floor(rnd() * 6)];
  let t = at + 2 + rnd() * 2.5;
  for (let k = 0; k < count; k++) {
    const note = SCALE.filter((x) => chord.slice(1).some((y) => (x - y) % 12 === 0) || rnd() < 0.15);
    const f = hz(note[Math.floor(rnd() * note.length)]), v = c.createGain(), pan = c.createStereoPanner(), g = 0.028 + rnd() * 0.02;
    pan.pan.value = rnd() * 1.2 - 0.6;
    v.gain.setValueAtTime(0, t); v.gain.linearRampToValueAtTime(g, t + 0.012); v.gain.exponentialRampToValueAtTime(0.0001, t + 2.6);
    for (const [m, x] of [[1, 1], [2.001, 0.16]]) { const o = c.createOscillator(), w = c.createGain(); o.frequency.value = f * m; w.gain.value = x; o.connect(w); w.connect(v); o.start(t); o.stop(t + 2.7); }
    v.connect(pan); b.into(pan);
    t += 0.9 + rnd() * 1.9;
  }
}

/** 最初の操作の後に音を使えるようにする (それより前は、ブラウザーが音を止めている) */
function wake() {
  if (!ctx) {
    try { ctx = new AudioContext({ latencyHint: 'interactive' }); bus = build(ctx); } catch (e) { console.warn(e); ctx = null; return; }
    level(0);
  }
  if (ctx.state === 'suspended' && !document.hidden) ctx.resume();
  if (on) music(true);
}
for (const e of ['pointerdown', 'keydown']) addEventListener(e, wake, { capture: true });
document.addEventListener('visibilitychange', () => { if (ctx) document.hidden ? ctx.suspend() : ctx.resume(); });

function level(sec = 0.15) {
  if (!bus) return;
  // つまみの真ん中が、聞こえ方でも半分くらいになるように 2 乗する
  bus.fx.gain.setTargetAtTime(set.off ? 0 : set.fx ** 2 * 1.5, ctx.currentTime, sec / 3 + 0.001);
  bus.bgm.gain.setTargetAtTime(set.off || !on ? 0 : set.bgm ** 2 * 2.2, ctx.currentTime, on ? 0.7 : 0.35);
}
export const settings = () => ({ ...set });
export function change(x) { set = { ...set, ...x }; store.set('sound', set); level(); if (on) music(true); }

/** 効果音を鳴らす。delay = 何ミリ秒後か、big = 強さ */
export function play(name, delay = 0, big = 1) {
  if (!ctx || ctx.state !== 'running' || set.off || !set.fx) return;
  const s = ctx.createBufferSource(), g = ctx.createGain();
  const tuned = ['turn', 'win', 'end'].includes(name);
  s.buffer = bus.sounds[name]; s.playbackRate.value = tuned ? 1 : 0.95 + Math.random() * 0.1; g.gain.value = big * (tuned ? 1 : 0.86 + Math.random() * 0.2);
  s.connect(g); g.connect(bus.fx); s.start(ctx.currentTime + delay / 1000);
  playing.add(s); s.onended = () => playing.delete(s);
}
/** これから鳴る予定の音を取り消す。動きを飛ばした時に使う */
export function hush() { for (const s of playing) { try { s.stop(); } catch { /* 鳴り終わっている */ } } playing.clear(); }

/** 対戦中だけ BGM を流す */
export function music(want) {
  on = want;
  level();
  if (!ctx || tune || !want || set.off || !set.bgm) return;
  let n = Math.floor(Math.random() * CHORDS.length), next = ctx.currentTime + 0.2;
  const ahead = () => {
    // 流さなくなったら、次の和音を足さずに自然に終わらせる
    if (!on || set.off || !set.bgm) { clearInterval(tune); tune = null; return; }
    while (next < ctx.currentTime + 4) { phrase(bus, n++, Math.max(next, ctx.currentTime + 0.05)); next += BAR; }
  };
  tune = setInterval(ahead, 1000);
  ahead();
}
