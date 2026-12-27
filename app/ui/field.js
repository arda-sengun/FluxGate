// Kapıdan geçen akım. `window.setFlow(0..1)` kapıyı açar ya da kapatır.
{
const field = document.getElementById('field'), calm = matchMedia('(prefers-reduced-motion: reduce)');
const Y = [...Array(14)].map((_, i) => (i - 6.5) * 22);
field.innerHTML = Y.map(() => '<path/>').join('');
// Çizim yalnızca kapı değişirken ve açıldıktan sonra kısa bir süre döner, sonra tamamen durur.
const FLOW = 6000, STEP = 1000 / 30;
let k = 0, goal = 0, run = 0, prev = 0, until = 0, busy = false;
const base = Y.map((y0, i) => [...Array(23)].map((_, n) => {
  const x = -10 + n * 20, u = x - 210, shut = Math.sign(y0) * Math.sqrt(y0 * y0 + 102 * 102 * Math.exp(-((u / 118) ** 2)));
  return [x, 200 + shut, 200 + y0 * (1 - .86 * Math.exp(-((u / 120) ** 2)))];
}));
// k = 0: çizgiler kapalı kapının çevresinden dolanır. k = 1: hepsi kapıdan geçer.
function shape() {
  base.forEach((pts, i) => {
    const p = field.children[i], at = pts.map(([x, a, b]) => [x, a + (b - a) * k]);
    let d = `M${at[0][0]} ${at[0][1].toFixed(1)}`;
    for (let n = 1; n < at.length - 1; n++) d += `Q${at[n][0]} ${at[n][1].toFixed(1)} ${(at[n][0] + at[n + 1][0]) / 2} ${((at[n][1] + at[n + 1][1]) / 2).toFixed(1)}`;
    p.setAttribute('d', d); p.style.opacity = .4 + .6 * k;
    p.setAttribute('stroke-dasharray', k > .02 ? `${70 - 20 * k} ${22 * k}` : 'none');
  });
}
const flow = () => { for (let i = 0; i < Y.length; i++) field.children[i].setAttribute('stroke-dashoffset', (-run * (1 + i % 3 * .25)).toFixed(1)); };
function loop(now) {
  const dt = now - prev;
  if (dt >= STEP - 4) {
    prev = now; const step = Math.min(50, dt), left = Math.min(1, Math.max(0, (until - now) / 1500));
    if (k !== goal) { k += (goal - k) * (1 - Math.exp(-step / 190)); if (Math.abs(goal - k) < .002) k = goal; shape(); }
    run += step * .09 * k * left; flow();
    if (k === goal && (now >= until || k === 0)) { busy = false; return; }
  }
  requestAnimationFrame(loop);
}
function wake() {
  if (calm.matches) { k = goal; shape(); return; }
  until = performance.now() + FLOW;
  if (!busy) { busy = true; prev = performance.now(); requestAnimationFrame(loop); }
}
window.setFlow = next => { if (next !== goal) { goal = next; wake(); } };
document.addEventListener('visibilitychange', () => { if (!document.hidden && goal) wake(); });
document.getElementById('power').addEventListener('pointerenter', () => { if (goal === 1) wake(); });
shape();
}
