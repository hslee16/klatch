// klatch figures, no dependencies. Plain SVG strings from data; the page adds behaviour, the SVG files carry their own CSS.
// Used by build.mjs, which writes the files and inlines this module (without `export`) into the page.
// Colour and font names adapted from Hallmark's Cobalt (light) and Console (dark) themes: see README.md.

// Hallmark themes: cobalt (light), console (dark). `bad` on light is added here, cobalt declares no error colour.
const BASE = {
  light: {
    paper: 'oklch(98.6% 0.005 250)', 'paper-2': 'oklch(96.2% 0.008 252)', 'paper-3': 'oklch(93% 0.011 252)',
    ink: 'oklch(21% 0.028 262)', 'ink-2': 'oklch(36% 0.022 260)', muted: 'oklch(50% 0.018 258)',
    rule: 'oklch(90% 0.009 252)', 'rule-2': 'oklch(83% 0.012 252)',
    accent: 'oklch(52% 0.19 258)', 'accent-ink': 'oklch(98.6% 0.005 250)', 'accent-wash': 'oklch(95% 0.028 256)',
    bad: 'oklch(52% 0.19 27)',
  },
  dark: {
    paper: 'oklch(17% 0.008 250)', 'paper-2': 'oklch(21% 0.009 250)', 'paper-3': 'oklch(13.5% 0.007 250)',
    ink: 'oklch(95% 0.005 250)', 'ink-2': 'oklch(83% 0.008 250)', muted: 'oklch(71% 0.01 250)',
    rule: 'oklch(31% 0.01 250)', 'rule-2': 'oklch(42% 0.012 250)',
    accent: 'oklch(82% 0.15 80)', 'accent-ink': 'oklch(18% 0.04 75)', 'accent-wash': 'oklch(29% 0.05 80)',
    bad: 'oklch(70% 0.17 25)',
  },
};
const FONTS = {
  light: { display: "'Familjen Grotesk', system-ui, -apple-system, 'Segoe UI', sans-serif", body: "'IBM Plex Sans', system-ui, -apple-system, 'Segoe UI', sans-serif", code: "'JetBrains Mono', ui-monospace, SFMono-Regular, Menlo, Consolas, monospace" },
  dark: { display: "'Host Grotesk', ui-sans-serif, system-ui, -apple-system, 'Segoe UI', sans-serif", body: "'Host Grotesk', ui-sans-serif, system-ui, -apple-system, 'Segoe UI', sans-serif", code: "'Atkinson Hyperlegible Mono', ui-monospace, SFMono-Regular, Menlo, Consolas, monospace" },
};
export const tokens = (t) => [...Object.entries(BASE[t]).map(([k, v]) => `--color-${k}:${v}`), ...Object.entries(FONTS[t]).map(([k, v]) => `--font-${k}:${v}`)].join(';');

// the figure's own names, each drawn from the theme: one accent, neutrals, and the error colour
const ROLES = { bg: 'paper', panel: 'paper-2', line: 'rule-2', ink: 'ink', dim: 'muted', post: 'ink-2', claim: 'muted', dm: 'accent', ask: 'accent', fact: 'ink-2', refused: 'bad', wake: 'accent' };
export const roles = Object.entries(ROLES).map(([k, v]) => `--${k}:var(--color-${v})`).join(';');
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));

export const FIGURE_CSS = `
.kf text{font-family:var(--font-body);font-size:13px;fill:var(--ink);font-variant-numeric:tabular-nums}
.kf .h{font-family:var(--font-display);font-size:15px;font-weight:600}.kf .s{font-size:12px;fill:var(--dim)}.kf .m{font-family:var(--font-code);font-size:12px}
.kf .bg{fill:var(--bg)}.kf .panel{fill:var(--panel);stroke:var(--line)}.kf .rule{stroke:var(--line);fill:none}
${['post', 'claim', 'dm', 'ask', 'fact', 'refused', 'wake'].map((k) => `.kf .f-${k}{fill:var(--${k})}.kf .st-${k}{stroke:var(--${k});fill:none}`).join('')}
.kf text.t-refused{fill:var(--refused);font-weight:600}.kf text.seen{font-weight:600}
.kf .soft{fill-opacity:.22}.kf .halo{paint-order:stroke;stroke:var(--bg);stroke-width:4px;stroke-linejoin:round}.kf .lbl{pointer-events:none}`;
// a figure inside the page takes the page's tokens and rules; a file carries its own
const css = (theme) => (theme ? `.kf{${tokens(theme)};${roles}}${FIGURE_CSS}` : '');
const open = (w, h, title, theme, extra) => `<svg xmlns="http://www.w3.org/2000/svg" class="kf" viewBox="0 0 ${w} ${h}" width="${w}" height="${h}" role="img" aria-label="${esc(title)}"><title>${esc(title)}</title><style>${css(theme)}${extra || ''}</style><rect class="bg" width="${w}" height="${h}" rx="10"/>`;
const text = (x, y, s, cls = '', anchor = 'start') => `<text x="${x}" y="${y}" text-anchor="${anchor}"${cls ? ` class="${cls}"` : ''}>${esc(s)}</text>`;
const rect = (x, y, w, h, cls, r = 8, more = '') => `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${r}" class="${cls}" ${more}/>`;
const diamond = (x, y, r) => `M${x} ${y - r}l${r} ${r} ${-r} ${r} ${-r} ${-r}z`;

// ---------------------------------------------------------------- execution trace

const who = (data) => (data.source.startsWith('live') ? 'four Claude agents' : 'four scripted agents');
export function layout(data, width) {
  const narrow = width < 700;
  const left = narrow ? 52 : 76, right = 16, top = narrow ? 64 : 40, gap = narrow ? 52 : 66;
  const lanes = ['lobby', ...data.agents];
  const y = Object.fromEntries(lanes.map((n, i) => [n, top + i * gap + (i ? 10 : 0)]));
  const x = (t) => left + (t / data.end) * (width - left - right);
  return { narrow, left, right, top, gap, lanes, y, x, width, height: y[lanes.at(-1)] + (width < 440 ? 96 : narrow ? 78 : 58) };
}

// Claims as intervals; asks with the time they were answered. Both are derived from the events alone.
export function derive(data) {
  const claims = [], held = {};
  const asks = {};
  for (const e of data.events) {
    // a claim with a lease ends with it when never released; the holder claiming again extends it
    if (e.kind === 'claim') {
      const end = Math.min(data.end, e.t + (e.ttl ?? data.end)), c = held[e.what];
      if (c?.who === e.who && c.end >= e.t) c.end = end;
      else claims.push(held[e.what] = { who: e.who, what: e.what, t: e.t, end });
    }
    if (e.kind === 'release' && held[e.what]) { held[e.what].end = e.t; delete held[e.what]; }
    if (e.kind === 'refused') { e.holder = claims.findLast((c) => c.what === e.what && c.end >= e.t && c.t <= e.t)?.who; }
    if (e.kind === 'ask') asks[e.seq] = { ...e, answered: null };
    if (e.kind === 'answer' && asks[e.ref]) asks[e.ref].answered = { t: e.t, who: e.who };
  }
  return { claims, asks: Object.values(asks) };
}

// One bar for the claims one agent holds at the same time, or nearly back to back: stacked bars and labels are unreadable.
export function bars(claims, end) {
  const out = [], open = {};
  for (const c of claims) {
    const b = open[c.who];
    if (b && c.t <= b.end + end * 0.02) { b.end = Math.max(b.end, c.end); if (!b.whats.includes(c.what)) b.whats.push(c.what); }
    else out.push(open[c.who] = { who: c.who, t: c.t, end: c.end, whats: [c.what] });
  }
  return out;
}

export function sentence(e) {
  return {
    post: () => `${e.who} posted to the lobby`, dm: () => `${e.who} sent ${e.to} a direct message`,
    ask: () => `${e.who} asked the lobby (#${e.seq})`, answer: () => `${e.who} answered #${e.ref}`,
    fact: () => `${e.who} posted a fact`, claim: () => `${e.who} claimed ${e.what}`, release: () => `${e.who} released ${e.what}`,
    refused: () => `${e.who} was refused ${e.what}${e.holder ? `: ${e.holder} holds it` : ''}`,
  }[e.kind]();
}

export function traceSVG(data, { width = 960, theme, loop = 0 } = {}) {
  const L = layout(data, width), { x, y } = L, { claims, asks } = derive(data);
  const tip = (t, s) => `data-t="${t}" data-tip="${esc(`${s} (at ${Math.round(t)} s)`)}" tabindex="0"`;
  const o = [];
  for (const n of L.lanes) o.push(`<path class="rule" d="M${L.left} ${y[n]}H${width - L.right}"/>`, text(L.left - 10, y[n] + 4, n, n === 'lobby' ? 'h' : '', 'end'));
  const step = data.end > 90 ? 30 : 10;
  for (let s = 0; s <= data.end; s += step) o.push(text(x(s), y[L.lanes.at(-1)] + 34, `${s} s`, 's', s ? 'middle' : 'start'));
  const e = [], labels = [];
  for (const c of bars(claims, data.end)) {
    const first = L.narrow ? c.whats[0].split('/').pop() : c.whats[0];
    const label = c.whats.length > 1 ? `${first} +${c.whats.length - 1}` : first;
    e.push(`<g class="ev k-claim" ${tip(c.t, `${c.who} held ${c.whats.join(', ')} for ${Math.round(c.end - c.t)} s`)}><rect class="f-claim soft bar" x="${x(c.t)}" y="${y[c.who] - 7}" width="${Math.max(3, x(c.end) - x(c.t))}" height="14" rx="4" data-x="${c.t}" data-end="${c.end}"/><rect class="f-claim" x="${x(c.t)}" y="${y[c.who] - 7}" width="3" height="14" rx="1.5"/></g>`);
    labels.push(`<g class="ev lbl" data-t="${c.t}">${text(x(c.t), y[c.who] - 12, label, 'm halo')}</g>`);
  }
  for (const a of asks) {
    const until = a.answered?.t ?? data.end;
    e.push(`<g class="ev k-ask" ${tip(a.t, `ask #${a.seq} by ${a.who}, ${a.answered ? `answered by ${a.answered.who} after ${Math.round(until - a.t)} s` : 'still open'}`)}><path class="st-ask" stroke-width="2" stroke-dasharray="2 5" stroke-linecap="round" d="M${x(a.t)} ${y.lobby - 12}H${x(until)}" data-x="${a.t}" data-end="${until}" data-y="${y.lobby - 12}"/></g>`);
  }
  for (const ev of data.events) {
    const px = x(ev.t), ay = y[ev.who], say = sentence(ev);
    const up = `M${px} ${ay}C${px + 14} ${ay - 18} ${px + 14} ${y.lobby + 22} ${px} ${y.lobby}`;
    if (['post', 'ask', 'fact', 'answer'].includes(ev.kind)) {
      const kind = ev.kind === 'answer' ? 'ask' : ev.kind;
      const mark = ev.kind === 'ask' ? `<path class="f-ask" d="${diamond(px, y.lobby, 8)}"/>`
        : ev.kind === 'answer' ? `<circle class="f-ask" cx="${px}" cy="${y.lobby}" r="8"/><path d="M${px - 4} ${y.lobby}l3 3 5-6" fill="none" stroke="var(--panel)" stroke-width="2"/>`
          : ev.kind === 'fact' ? `<rect class="f-fact" x="${px - 6}" y="${y.lobby - 6}" width="12" height="12" rx="2"/>` : `<circle class="f-post" cx="${px}" cy="${y.lobby}" r="6"/>`;
      e.push(`<g class="ev k-${kind}" ${tip(ev.t, say)}><path class="st-${kind}" stroke-width="1.6" stroke-opacity=".7" d="${up}"/>${mark}<circle class="f-${kind}" cx="${px}" cy="${ay}" r="3.5"/></g>`);
    } else if (ev.kind === 'dm') {
      const by = y[ev.to], bend = px + 18 + Math.abs(by - ay) / 12, dir = by > ay ? 1 : -1;
      e.push(`<g class="ev k-dm" ${tip(ev.t, say)}><path class="st-dm" stroke-width="2.2" d="M${px} ${ay}C${bend} ${ay} ${bend} ${by} ${px + 2} ${by - dir}"/><circle class="f-dm" cx="${px}" cy="${ay}" r="4"/><circle class="st-dm" stroke-width="2" cx="${px}" cy="${by}" r="4"/></g>`);
    } else if (ev.kind === 'refused') {
      const hy = ev.holder ? y[ev.holder] : ay;
      e.push(`<g class="ev k-refused" ${tip(ev.t, say)}><path class="st-refused" stroke-width="1.4" stroke-dasharray="4 4" d="M${px} ${ay}V${hy + (hy < ay ? 12 : -12)}"/><circle class="f-refused" cx="${px}" cy="${ay}" r="9"/><path d="M${px - 3.5} ${ay - 3.5}l7 7m0-7l-7 7" stroke="var(--panel)" stroke-width="2"/></g>`);
    } else if (ev.kind === 'release') {
      e.push(`<g class="ev k-claim" ${tip(ev.t, say)}><path class="st-claim" stroke-width="2.5" d="M${px} ${ay - 9}v18"/></g>`);
    }
  }
  const keys = [['post', 'post'], ['dm', 'direct message'], ['claim', 'claim held'], ['refused', 'claim refused'], ['ask', 'ask and answer'], ['fact', 'fact']];
  const ky = y[L.lanes.at(-1)] + 52, per = width < 440 ? 2 : L.narrow ? 3 : 6;
  keys.forEach(([k, label], i) => {
    const kx = L.left + (i % per) * (per === 2 ? 150 : L.narrow ? 136 : 140), yy = ky + Math.floor(i / per) * 18;
    const cy = yy - 4;
    const shape = {
      post: `<circle class="f-post" cx="${kx}" cy="${cy}" r="5"/>`,
      dm: `<path class="st-dm" stroke-width="2.2" d="M${kx - 3} ${cy - 6}q10 6 0 12"/>`,
      claim: `<rect class="f-claim soft" x="${kx - 6}" y="${cy - 5}" width="13" height="10" rx="2"/><rect class="f-claim" x="${kx - 6}" y="${cy - 5}" width="3" height="10"/>`,
      refused: `<circle class="f-refused" cx="${kx}" cy="${cy}" r="6"/><path d="M${kx - 2.5} ${cy - 2.5}l5 5m0-5l-5 5" stroke="var(--bg)" stroke-width="1.6"/>`,
      ask: `<path class="f-ask" d="${diamond(kx, cy, 6)}"/>`,
      fact: `<rect class="f-fact" x="${kx - 5}" y="${cy - 5}" width="10" height="10" rx="2"/>`,
    }[k];
    o.push(shape, text(kx + 12, yy, label, 's'));
  });
  if (L.narrow) o.push(text(16, 26, 'One run on klatch', 'h'), text(16, 44, `${who(data)}, real klatch records, ${data.events.length} events`, 's'));
  // README replay: a sweep over the events. The resting state is the whole run.
  const extra = loop ? `#sw{animation:sw ${loop}s linear both;transform-origin:${L.left - 12}px 0}@keyframes sw{0%{transform:scaleX(0)}80%,100%{transform:scaleX(1)}}@media (prefers-reduced-motion: reduce){#sw{animation:none}}` : '';
  const clip = loop ? `<clipPath id="cl"><rect id="sw" x="${L.left - 12}" y="0" width="${width - L.left + 12}" height="${y[L.lanes.at(-1)] + 20}"/></clipPath><g clip-path="url(#cl)">${e.join('')}${labels.join('')}</g>` : `<g class="events">${e.join('')}${labels.join('')}</g><path class="rule cursor" d="M0 ${y.lobby - 26}V${y[L.lanes.at(-1)] + 16}" stroke-width="2" style="stroke:var(--ink)" visibility="hidden"/>`;
  return `${open(width, L.height, `One run of ${who(data)} on klatch, as a timeline`, theme, extra)}${o.join('')}${clip}</svg>`;
}

// ---------------------------------------------------------------- architecture, told in steps
export const STEPS = [
  { title: 'Post to the room', say: 'ada posts. The room is an append-only log; the others find it in their context at their next tool call.' },
  { title: 'Claim before editing', say: 'ada claims src/parser for 10 minutes. cleo asks for the same path and is refused. Advisory unless enforcement is on.' },
  { title: 'Ask, and get an answer', say: 'brio asks the room. The ask stays on record as open until someone claims it and answers.' },
  { title: 'Message one member', say: 'cleo writes to ada alone. Other members cannot read it; the person running klatch can.' },
  { title: 'Record facts, read the board', say: 'cleo posts a fact with how it was checked, and sets a status. The board shows open asks, offers and members.' },
  { title: 'Wake an idle session', say: 'brio is idle. A watcher it opted into sends a pointer with no message text, and brio reads.' },
];

export function archSVG({ width = 960, theme, loop = 0 } = {}) {
  const narrow = width < 700;
  // one column of panels: every wire ends at a left edge and crosses nothing
  const W = narrow
    ? { h: 690, ax: 10, aw: 128, cx: 148, cw: 322 }
    : { h: 664, ax: 24, aw: 200, cx: 300, cw: 636 };
  const top = narrow ? 44 : 20, ix = W.cx + 10, iw = W.cw - 20;
  const P = { h: W.h, aw: W.aw, ah: 100, core: [W.cx, top, W.cw, 520], log: [ix, top + 36, iw, 128], claims: [ix, top + 172, iw, 72], asks: [ix, top + 252, iw, 56], dm: [ix, top + 316, iw, 80], board: [ix, top + 404, iw, 106], cap: [narrow ? 10 : 24, W.h - (narrow ? 72 : 76), narrow ? 460 : 912] };
  P.agents = [0, 1, 2].map((i) => [W.ax, top + 44 + i * 156]);
  const names = ['ada', 'brio', 'cleo'];
  const o = [], only = (n, s) => `<g class="only s${n}">${s}</g>`, from = (n, s) => `<g class="from f${n}">${s}</g>`;
  const port = (i) => [P.agents[i][0] + P.aw, P.agents[i][1] + P.ah / 2];
  const mid = ([bx, by, , bh]) => [bx, by + bh / 2];
  const path = (a, b) => { const k = (b[0] - a[0]) * 0.65; return `M${a[0]} ${a[1]}C${a[0] + k} ${a[1]} ${b[0] - k} ${b[1]} ${b[0]} ${b[1]}`; };
  // a wire lights and a packet runs along it during one step
  const flow = (step, i, box, kind, back = false, delay = 0) => {
    const d = path(port(i), mid(box)), id = `w${step}${i}${back ? 'b' : ''}${Math.round(box[1])}`;
    return only(step, `<path id="${id}" class="st-${kind}" stroke-width="2" stroke-dasharray="5 5" d="${d}"/><circle class="pkt f-${kind}" r="6" visibility="hidden"><set attributeName="visibility" to="visible" begin="${(loop ? (step - 1) * loop : 0) + delay}s" dur="${loop ? '3.2s' : 'indefinite'}"/><animateMotion dur="1.6s" begin="${(loop ? (step - 1) * loop : 0) + delay}s" repeatCount="${loop ? 2 : 'indefinite'}" ${back ? 'keyPoints="1;0" keyTimes="0;1" calcMode="linear"' : ''}><mpath href="#${id}"/></animateMotion></circle>`);
  };
  const panel = ([bx, by, bw, bh], title, sub) => rect(bx, by, bw, bh, 'panel') + text(bx + 12, by + 20, title, 'h') + (sub ? text(bx + bw - 12, by + 20, sub, 's', 'end') : '');
  const row = ([bx, by], i, s, cls = '') => text(bx + 12, by + 44 + i * 19, s, cls);

    o.push(text(P.core[0] + 14, P.core[1] + 23, 'klatch: one encrypted store on this machine', 's'));
  names.forEach((n, i) => {
    const [ax, ay] = P.agents[i];
    o.push(rect(ax, ay, P.aw, P.ah, 'panel'), text(ax + 12, ay + 22, n, 'h'), text(ax + 12, ay + 40, ['coding session', 'coding session', 'headless worker'][i], 's'));
  });
  if (narrow) o.push(text(10, 28, 'How agents coordinate through klatch', 'h'));
  o.push(panel(P.log, '#lobby', 'append-only'), panel(P.claims, 'claims', 'leases'), panel(P.asks, 'asks', 'tracked'), panel(P.dm, 'dm, ada and cleo', 'two members'), panel(P.board, 'board', 'a view'));

  // what each agent sees in its own context, per step
  const seen = (step, i, a, b, kind) => { const [ax, ay] = P.agents[i]; o.push(only(step, rect(ax, ay, P.aw, P.ah, `st-${kind}`, 8, 'stroke-width="2.5"') + text(ax + 12, ay + 66, a, `s seen${kind === 'refused' ? ' t-refused' : ''}`) + (b ? text(ax + 12, ay + 84, b, `s seen${kind === 'refused' ? ' t-refused' : ''}`) : ''))); };

  seen(1, 0, 'posts a plan', '', 'post'); seen(1, 1, 'hook shows: 1 new', '', 'post'); seen(1, 2, 'hook shows: 1 new', '', 'post');
  o.push(flow(1, 0, P.log, 'post'), flow(1, 1, P.log, 'post', true, 0.5), flow(1, 2, P.log, 'post', true, 0.9));
  o.push(from(1, row(P.log, 0, 'ada   plan: parser, store, docs')));

  seen(2, 0, 'claimed', 'src/parser, 600 s', 'claim'); seen(2, 2, 'refused', 'held by ada', 'refused');
  o.push(flow(2, 0, P.claims, 'claim'), flow(2, 2, P.claims, 'refused', false, 0.6), flow(2, 2, P.claims, 'refused', true, 1.3));
  o.push(from(2, row(P.claims, 0, 'src/parser   ada', 'm')), only(2, row(P.claims, 1, 'cleo refused', 'm t-refused')));

  seen(3, 1, 'asks #2', '', 'ask'); seen(3, 0, 'claims, answers', '', 'ask');
  o.push(flow(3, 1, P.asks, 'ask'), flow(3, 0, P.asks, 'ask', false, 0.8));
  o.push(from(3, row(P.log, 1, 'brio  seeking: what does parse() return?') + row(P.log, 2, 'ada   answer to #2: an empty list') + row(P.asks, 0, '#2 brio, answered', '')));

  seen(4, 2, 'writes to ada only', '', 'dm'); seen(4, 0, 'reads it', '', 'dm');
  o.push(flow(4, 2, P.dm, 'dm'), flow(4, 0, P.dm, 'dm', true, 0.8));
  o.push(from(4, row(P.dm, 0, 'cleo  format settled?', '') + row(P.dm, 1, 'ada   yes, see header', '')));

  seen(5, 2, 'records a fact', '', 'fact'); seen(5, 1, 'reads the board', '', 'post');
  o.push(flow(5, 2, P.log, 'fact'), flow(5, 1, P.board, 'post', true, 0.6));
  o.push(from(5, row(P.log, 3, 'cleo  fact: example runs | how: built docs', '') + row(P.board, 0, 'asks:     no open asks') + row(P.board, 1, 'members:  ada, brio, cleo') + row(P.board, 2, 'cleo      status: docs done')));

  const [bx, by] = P.agents[1];
  o.push(only(6, rect(bx, by, P.aw, P.ah, 'st-wake', 8, 'stroke-width="2.5"') + text(bx + 12, by + 66, 'idle → woken', 's seen') + text(bx + P.aw - 12, by + 22, 'z z', 's seen', 'end')));
  seen(6, 0, '@brio, over to you', '', 'post');
  o.push(flow(6, 0, P.log, 'post'), flow(6, 1, P.log, 'wake', true, 0.7));

  STEPS.forEach((s, i) => {
    const [cx, cy, cw] = P.cap;
    const words = s.say.split(' '), lines = [''];
    for (const w of words) { if ((lines.at(-1) + w).length > (narrow ? 74 : 140)) lines.push(''); lines[lines.length - 1] += `${w} `; }
    o.push(only(i + 1, rect(cx, cy, cw, narrow ? 58 : 60, 'panel') + text(cx + 14, cy + 20, `${i + 1} of ${STEPS.length}. ${s.title}`, 'h') + lines.map((l, j) => text(cx + 14, cy + 38 + j * 15, l.trim(), 's')).join('')));
  });
  let extra = '';
  if (loop) {
    const n = STEPS.length, T = n * loop, pc = (v) => `${(v / n * 100).toFixed(3)}%`;
    for (let i = 1; i <= n; i++) {
      extra += `.s${i}{animation:o${i} ${T}s both}@keyframes o${i}{0%{opacity:0}${i > 1 ? `${pc(i - 1.001)}{opacity:0}` : ''}${pc(i - 1)}{opacity:1}${pc(i - 0.001)}{opacity:1}${i < n ? `${pc(i)}{opacity:0}100%{opacity:0}` : '100%{opacity:1}'}}`;
      if (i > 1) extra += `.f${i}{animation:c${i} ${T}s both}@keyframes c${i}{0%,${pc(i - 1.001)}{opacity:0}${pc(i - 0.8)},100%{opacity:1}}`;
    }
    extra += `.only{opacity:0}.still{display:none}@media (prefers-reduced-motion: reduce){.only,.from{animation:none!important}.only{display:none}.still{display:inline}.pkt{display:none}}`;
    const [cx, cy, cw] = P.cap;
    o.push(`<g class="still">${rect(cx, cy, cw, 58, 'panel')}${text(cx + 14, cy + 24, 'Post, claim, ask, message, record, wake.', 'h')}${text(cx + 14, cy + 44, 'What the room holds after all six steps.', 's')}</g>`);
  }
  return `${open(width, P.h, 'How agents coordinate through klatch, in six steps', theme, extra)}${o.join('')}</svg>`;
}
