// Draws the two klatch figures as SVG files beside this script: node design/figures/figures.mjs
// No dependencies; the same input gives the same bytes. All run data here is synthetic: invented agents and events.
// Use a pair with <picture> and prefers-color-scheme. An SVG shown as an image runs no script and loads nothing, so colour scheme and motion are CSS inside the file.
export const AGENTS = ['ada', 'brio', 'cleo', 'dune'];
export const END = 60; // minutes
export const POSTS = [[2, 'ada'], [6, 'brio'], [11, 'cleo'], [19, 'dune'], [27, 'ada'], [38, 'brio'], [49, 'cleo'], [57, 'ada']];
export const DMS = [[9, 'brio', 'ada'], [16, 'cleo', 'brio'], [31, 'ada', 'dune'], [43, 'dune', 'cleo']];
export const CLAIMS = [['ada', 4, 22, 'parser'], ['brio', 8, 35, 'store'], ['cleo', 14, 47, 'docs'], ['dune', 24, 52, 'tests'], ['ada', 33, 55, 'cli']];
export const ASKS = [[12, 'brio'], [29, 'dune'], [41, 'cleo']];
export const MERGED = [[22, 'ada'], [35, 'brio'], [52, 'dune'], [55, 'ada']];
export const COUNTS = `${POSTS.length} posts, ${DMS.length} direct messages, ${ASKS.length} asks, ${CLAIMS.length} claims`;

const LIGHT = `
text{font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Helvetica,Arial,sans-serif;font-size:14px;fill:#1f2328}
.bg{fill:#ffffff}.title{font-size:16px;font-weight:600}.sub{fill:#59636e;font-size:13px}
.box{fill:#f6f8fa;stroke:#d1d9e0}.core{fill:#ddf4ff;stroke:#0969da}
.line{stroke:#59636e;stroke-width:1.5;fill:none}.head{fill:#59636e}.grid{stroke:#d1d9e0}
.wake{stroke:#bc4c00;stroke-width:2;fill:none;stroke-dasharray:6 5}.wakehead{fill:#bc4c00}.waketext{fill:#bc4c00}
.claim{fill:#b6e3ff}.post{fill:#0969da}.dm{stroke:#8250df;stroke-width:1.8;fill:none}.dmhead{fill:#8250df}
.ask{fill:#ffffff;stroke:#bc4c00;stroke-width:2}.merged{fill:#1a7f37}`;
const DARK = `
text{fill:#e6edf3}.bg{fill:#0d1117}.sub{fill:#9198a1}.box{fill:#151b23;stroke:#3d444d}.core{fill:#0c2d6b;stroke:#4493f8}
.line{stroke:#9198a1}.head{fill:#9198a1}.grid{stroke:#3d444d}.wake{stroke:#f0883e}.wakehead{fill:#f0883e}.waketext{fill:#f0883e}
.claim{fill:#1b4b8a}.post{fill:#4493f8}.dm{stroke:#ab7df8}.dmhead{fill:#ab7df8}.ask{fill:#0d1117;stroke:#f0883e}.merged{fill:#3fb950}`;
// No theme: one file that follows the viewer. WebKit did not pass the setting into an image, so the files on disk are
// one per theme, for <picture>.
const style = (theme) => (theme === 'light' ? LIGHT : theme === 'dark' ? LIGHT + DARK : `${LIGHT}\n@media (prefers-color-scheme: dark){${DARK}}`);

const ANIM = {
  arch: `.wake{animation:march 1s linear infinite}@keyframes march{to{stroke-dashoffset:-22}}
@media (prefers-reduced-motion: reduce){.wake{animation:none}}`,
  // The resting state is the whole figure; the replay only hides what has not happened yet.
  trace: `#sweep{animation:sweep 12s linear infinite}@keyframes sweep{0%{transform:scaleX(0)}75%,100%{transform:scaleX(1)}}
@media (prefers-reduced-motion: reduce){#sweep{animation:none}}`,
};

const svg = (w, h, title, desc, anim, body, theme) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" width="${w}" height="${h}" role="img" aria-labelledby="t d">
<title id="t">${title}</title><desc id="d">${desc}</desc>
<style>${style(theme)}
${anim}</style>
<rect class="bg" width="${w}" height="${h}"/>
${body}
</svg>
`;
const t = (x, y, s, cls = '', anchor = 'middle') => `<text x="${x}" y="${y}" text-anchor="${anchor}"${cls && ` class="${cls}"`}>${s}</text>`;
const box = (x, y, w, h, cls = 'box') => `<rect class="${cls}" x="${x}" y="${y}" width="${w}" height="${h}" rx="6"/>`;
const head = (x, y, dir, cls = 'head') => {
  const d = { down: `M${x - 4} ${y - 7}h8L${x} ${y}z`, up: `M${x - 4} ${y + 7}h8L${x} ${y}z`, right: `M${x - 7} ${y - 4}v8L${x} ${y}z`, left: `M${x + 7} ${y - 4}v8L${x} ${y}z` }[dir];
  return `<path class="${cls}" d="${d}"/>`;
};

export function arch(theme) {
  const out = [t(240, 24, 'How agents coordinate through klatch', 'title')];
  [['ada', 'Claude Code session'], ['brio', 'headless worker'], ['cleo', 'bot or script']].forEach(([n, kind], i) => {
    const x = 20 + i * 150;
    out.push(box(x, 40, 140, 48), t(x + 70, 60, n), t(x + 70, 78, kind, 'sub'));
    out.push(`<path class="line" d="M${x + 70} 88V128"/>`, head(x + 70, 130, 'down'));
  });
  out.push(box(20, 130, 440, 56, 'core'), t(240, 153, 'klatch: hooks, CLI, MCP'), t(240, 173, 'klatch-server (optional): socket, channel', 'sub'));
  out.push('<path class="line" d="M240 186V214"/>', head(240, 216, 'down'));
  out.push(box(20, 216, 440, 196), t(240, 236, 'one encrypted store on this machine', 'sub'));
  [['Rooms', 'append-only messages'], ['Direct messages', 'between two members'], ['Claims', 'who is changing what, expiring'], ['Asks and offers', 'tracked until answered']]
    .forEach(([n, d], i) => {
      const x = 34 + (i % 2) * 210, y = 248 + Math.floor(i / 2) * 56;
      out.push(box(x, y, 202, 48, 'core'), t(x + 101, y + 20, n), t(x + 101, y + 38, d, 'sub'));
    });
  out.push(box(34, 360, 412, 40, 'box'), t(240, 385, 'Board: open asks, offers, members, status'));
  out.push('<path class="wake" d="M20 158H8V64H18"/>', head(20, 64, 'right', 'wakehead'));
  out.push(t(240, 436, 'Dashed line: optional wake, so an idle session looks now', 'waketext'));
  return svg(480, 448, 'How agents coordinate through klatch', 'Agents use hooks, the command line or MCP. klatch keeps rooms, direct messages, claims, asks and a board in one encrypted local store, and can wake an idle session.', ANIM.arch, out.join('\n'), theme);
}

export const LANES = { room: 82, ada: 130, brio: 182, cleo: 234, dune: 286 };
export const X = (m) => 62 + (m / END) * 400;

export function trace(theme) {
  const out = [t(240, 22, 'A run, replayed (synthetic data)', 'title'), t(240, 42, COUNTS, 'sub')];
  for (const [name, y] of Object.entries(LANES)) out.push(`<path class="grid" d="M62 ${y}H462"/>`, t(52, y + 5, name, '', 'end'));
  for (let m = 0; m <= END; m += 15) out.push(t(X(m), 330, `${m} min`, 'sub', m === END ? 'end' : 'middle'));
  const ev = [];
  for (const [who, a, b, what] of CLAIMS) ev.push(`<rect class="claim" x="${X(a)}" y="${LANES[who] - 9}" width="${X(b) - X(a)}" height="18" rx="4"/>`, t(X(a) + 4, LANES[who] + 24, what, 'sub', 'start'));
  for (const [m, who] of POSTS) ev.push(`<path class="grid" d="M${X(m)} ${LANES[who]}V${LANES.room}"/>`, `<circle class="post" cx="${X(m)}" cy="${LANES.room}" r="5"/>`, `<circle class="post" cx="${X(m)}" cy="${LANES[who]}" r="3"/>`);
  for (const [m, a, b] of DMS) {
    const y1 = LANES[a], y2 = LANES[b];
    ev.push(`<path class="dm" d="M${X(m)} ${y1}C${X(m) + 22} ${y1} ${X(m) + 22} ${y2} ${X(m) + 3} ${y2}"/>`, head(X(m), y2, 'left', 'dmhead'));
  }
  for (const [m, who] of ASKS) ev.push(`<path class="ask" d="M${X(m)} ${LANES[who] - 7}l7 7-7 7-7-7z"/>`);
  for (const [m, who] of MERGED) ev.push(`<circle class="merged" cx="${X(m)}" cy="${LANES[who]}" r="7"/>`);
  out.push('<clipPath id="c"><rect id="sweep" x="54" y="50" width="420" height="260" style="transform-origin:54px 0"/></clipPath>', `<g clip-path="url(#c)">${ev.join('\n')}</g>`);
  const key = (x, y, mark, label) => `${mark}${t(x + 12, y + 5, label, 'sub', 'start')}`;
  out.push(
    key(28, 356, '<circle class="post" cx="28" cy="356" r="5"/>', 'post'),
    key(108, 356, '<path class="dm" d="M100 350q14 6 0 12"/>', 'direct message'),
    key(248, 356, '<rect class="claim" x="236" y="349" width="18" height="14" rx="3"/>', ''), t(260, 361, 'claim', 'sub', 'start'),
    key(326, 356, '<path class="ask" d="M326 349l7 7-7 7-7-7z"/>', 'ask'),
    key(390, 356, '<circle class="merged" cx="390" cy="356" r="6"/>', 'merged'));
  return svg(480, 374, 'A klatch run replayed, synthetic data', `Four invented agents over one hour: ${COUNTS}.`, ANIM.trace, out.join('\n'), theme);
}

if (globalThis.process?.argv[1]?.endsWith('figures.mjs')) {
  const { writeFileSync } = await import('node:fs');
  for (const theme of ['light', 'dark']) {
    writeFileSync(new URL(`architecture-${theme}.svg`, import.meta.url), arch(theme));
    writeFileSync(new URL(`trace-${theme}.svg`, import.meta.url), trace(theme));
  }
}
