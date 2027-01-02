const trace = DATA.trace;
const $ = (s, r = document) => r.querySelector(s), $$ = (s, r = document) => [...r.querySelectorAll(s)];
const plural = (n, one, many) => (n === 1 ? one : many);
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
// ---- architecture stepper
const arch = $('#arch');
let step = 1, auto = !reduced.matches, timer;
function drawArch() {
  arch.innerHTML = archSVG({ width: arch.clientWidth < 700 ? 480 : 960 });
  showStep(step);
}
function showStep(n) {
  step = n;
  $$('.only', arch).forEach((g) => { g.style.display = g.classList.contains(`s${n}`) ? 'inline' : 'none'; });
  $$('.from', arch).forEach((g) => { g.style.opacity = +[...g.classList].find((c) => /^f\d/.test(c)).slice(1) <= n ? 1 : 0; });
  if (reduced.matches) $$('.pkt', arch).forEach((p) => p.remove());
  $$('#steps button').forEach((b, i) => b.setAttribute('aria-current', i + 1 === n ? 'step' : 'false'));
}
let held = false;
for (const el of [arch, $('#steps')]) for (const [on, off] of [['pointerenter', 'pointerleave'], ['focusin', 'focusout']]) { el.addEventListener(on, () => { held = true; }); el.addEventListener(off, () => { held = false; }); }
function run() { clearInterval(timer); if (auto) timer = setInterval(() => { if (!held) showStep(step % STEPS.length + 1); }, 4200); $('#archplay').textContent = auto ? 'Pause' : 'Play'; }
$('#steps').innerHTML = STEPS.map((s, i) => `<button type="button" data-n="${i + 1}"><b>${i + 1}</b> ${['Post', 'Claim', 'Ask', 'DM', 'Facts', 'Wake'][i]}</button>`).join('');
$$('#steps button').forEach((b) => { b.onclick = () => { auto = false; run(); showStep(+b.dataset.n); }; });
$('#archplay').onclick = () => { auto = !auto; run(); };

// ---- execution trace
const host = $('#trace'), scrub = $('#scrub'), tipbox = $('#tip');
let T = trace.end, playing = false, last = 0, speed = 1, L;
const facts = derive(trace);
function drawTrace() {
  const w = Math.max(300, Math.min(1180, host.clientWidth));
  L = layout(trace, w);
  host.innerHTML = traceSVG(trace, { width: w });
  $$('.ev:not(.lbl)', host).forEach((g) => {
    const show = () => { const r = g.getBoundingClientRect(), h = $('#stage').getBoundingClientRect(); tipbox.textContent = g.dataset.tip; tipbox.hidden = false; tipbox.style.left = `${Math.max(0, Math.min(h.width - tipbox.offsetWidth, r.left - h.left + r.width / 2 - tipbox.offsetWidth / 2))}px`; tipbox.style.top = `${r.top - h.top - tipbox.offsetHeight - 6}px`; };
    let wait;
    const hide = () => { clearTimeout(wait); tipbox.hidden = true; };
    g.addEventListener('pointerenter', () => { wait = setTimeout(show, 800); }); g.addEventListener('focus', show); g.addEventListener('click', show);
    g.addEventListener('pointerleave', hide); g.addEventListener('blur', hide);
  });
  at(T);
}
function at(t) {
  T = Math.max(0, Math.min(trace.end, t));
  scrub.value = T;
  $$('.ev', host).forEach((g) => { const on = +g.dataset.t <= T; g.style.opacity = on ? '' : '0.5'; g.style.pointerEvents = on ? '' : 'none'; g.setAttribute('tabindex', on ? 0 : -1); });
  $$('[data-end]', host).forEach((el) => {
    const to = L.x(Math.max(+el.dataset.x, Math.min(T, +el.dataset.end)));
    if (el.tagName === 'rect') el.setAttribute('width', Math.max(3, to - L.x(+el.dataset.x)));
    else el.setAttribute('d', `M${L.x(+el.dataset.x)} ${el.dataset.y}H${to}`);
  });
  const c = $('.cursor', host);
  c.setAttribute('visibility', T < trace.end ? 'visible' : 'hidden');
  c.setAttribute('transform', `translate(${L.x(T)},0)`);
  const past = trace.events.filter((e) => e.t <= T), n = (k) => past.filter((e) => e.kind === k).length;
  const posts = n('post') + n('fact') + n('ask') + n('answer'), dms = n('dm'), held = facts.claims.filter((x) => x.t <= T && (x.end > T || (T >= trace.end && x.end === trace.end))).length;
  const refused = n('refused'), openAsks = facts.asks.filter((a) => a.t <= T && !(a.answered && a.answered.t <= T)).length, answered = n('answer');
  const values = [[posts, plural(posts, 'post', 'posts')], [dms, plural(dms, 'direct message', 'direct messages')], [held, plural(held, 'claim held now', 'claims held now')], [refused, plural(refused, 'claim refused', 'claims refused')], [openAsks, plural(openAsks, 'ask open', 'asks open')], [answered, plural(answered, 'ask answered', 'asks answered')]];
  $('#counters').innerHTML = values.map(([v, k]) => `<div><b>${v}</b><span>${k}</span></div>`).join('');
  $('#clock').textContent = `${T.toFixed(1)} s of ${Math.round(trace.end)} s`;
  $('#ticker').innerHTML = past.slice(-3).reverse().map((e) => `<li class="t-${e.kind === 'answer' ? 'ask' : e.kind === 'release' ? 'claim' : e.kind}"><time>${e.t.toFixed(1)}</time> ${sentence(e)}</li>`).join('') || '<li>Nothing yet.</li>';
}
function frame(now) {
  if (!playing) return;
  at(T + ((now - last) / 1000) * speed * 3); // 3x: a 55 s run plays in about 18 s at 1x
  last = now;
  if (T >= trace.end) return setPlaying(false);
  requestAnimationFrame(frame);
}
function setPlaying(p) {
  playing = p; $('#play').textContent = p ? 'Pause' : 'Play';
  if (p) { if (T >= trace.end) at(0); last = performance.now(); requestAnimationFrame(frame); }
}
$('#play').onclick = () => setPlaying(!playing);
$$('#speed button').forEach((b) => { b.onclick = () => { speed = +b.dataset.v; $$('#speed button').forEach((x) => x.setAttribute('aria-pressed', x === b)); }; });
scrub.max = trace.end; scrub.oninput = () => { setPlaying(false); at(+scrub.value); };

drawArch(); drawTrace(); run();
let width = innerWidth;
addEventListener('resize', () => { if (innerWidth !== width) { width = innerWidth; drawArch(); drawTrace(); } });
// ---- colour mode: the switch wins over the system setting
const mode = () => document.documentElement.dataset.mode || (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light');
const label = () => { $('#theme').textContent = mode() === 'dark' ? 'Light mode' : 'Dark mode'; };
$('#theme').onclick = () => { document.documentElement.dataset.mode = mode() === 'dark' ? 'light' : 'dark'; label(); };
const asked = new URLSearchParams(location.search).get('theme');
if (asked) document.documentElement.dataset.mode = asked;
label();
