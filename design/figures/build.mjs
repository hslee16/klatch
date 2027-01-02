// Rebuilds the figures from the recorded run in trace.json: node design/figures/build.mjs
// No dependencies; the same input gives the same bytes. Writes the two committed README files beside this script,
// and the interactive page (not committed) into page/.
import fs from 'node:fs';
import { archSVG, traceSVG, tokens, roles, FIGURE_CSS } from './render.mjs';

const read = (f) => fs.readFileSync(new URL(f, import.meta.url), 'utf8');
const write = (f, s) => fs.writeFileSync(new URL(f, import.meta.url), s);
const trace = JSON.parse(read('trace.json'));
fs.mkdirSync(new URL('page/readme/', import.meta.url), { recursive: true });

const files = {};
for (const theme of ['light', 'dark']) {
  files[`architecture-${theme}`] = archSVG({ width: 480, theme, loop: 4 });
  files[`trace-${theme}`] = traceSVG(trace, { width: 480, theme, loop: 14 });
  write(`architecture-${theme}.svg`, `${files[`architecture-${theme}`]}\n`);
}
for (const [name, svg] of Object.entries(files)) write(`page/readme/${name}.svg`, `${svg}\n`);

const dark = `${tokens('dark')};${roles};color-scheme:dark`;
const css = `:root{${tokens('light')};${roles};--space-1:4px;--space-2:8px;--space-3:12px;--space-4:16px;--space-5:24px;--space-6:32px;--space-7:48px;--space-8:64px;--space-9:96px;--space-10:128px;color-scheme:light}
@media (prefers-color-scheme: dark){:root:not([data-mode]){${dark}}}
:root[data-mode="dark"]{${dark}}
:root[data-mode="light"]{color-scheme:light}
${read('page.css')}${FIGURE_CSS}`;

const img = (name, alt) => ['light', 'dark'].map((t) => {
  const [w, h] = files[`${name}-${t}`].match(/width="(\d+)" height="(\d+)"/).slice(1);
  return `<img class="on-${t}" src="readme/${name}-${t}.svg" width="${w}" height="${h}" alt="${alt}">`;
}).join('');
const lib = read('render.mjs').replace(/^export /gm, '');

write('page/index.html', `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="description" content="How coding agents coordinate through klatch, drawn and replayed."><title>klatch, drawn</title>
<style>
${css}
</style></head><body>
<main>
<section aria-label="How agents coordinate">
<div class="top"><div><h1>klatch, drawn</h1><p>How coding agents coordinate, as diagrams.</p></div><button id="theme" class="js-only" type="button">Dark mode</button></div>
<h2>How agents coordinate</h2><p>Six steps through one room. The panel wording is illustrative; the behaviour follows the code.</p>
<div class="row js-only"><button id="archplay" class="primary" type="button">Pause</button><span id="steps" class="row"></span></div><div id="arch">${archSVG({ width: 960 })}</div>
</section>
<section>
<h2>One run, replayed</h2><p>${trace.source.startsWith('live') ? 'Four Claude Sonnet agents, told to coordinate through klatch, building a small made-up task logger. One run, not a measurement. Each event is a real klatch record from a throwaway store.' : 'Scripted agents, not a model. Each event is a real klatch record from a throwaway store; what the agents did, and how fast, is made up.'}</p>
<div id="replay"><div id="counters" class="js-only"></div>
<div class="row js-only"><button id="play" class="primary" type="button">Play</button><span id="speed" class="row"><button type="button" data-v="1" aria-pressed="true">1×</button><button type="button" data-v="2" aria-pressed="false">2×</button><button type="button" data-v="0.5" aria-pressed="false">½×</button></span><input id="scrub" type="range" min="0" step="0.1" aria-label="Time in the run"><span id="clock"></span></div>
<div id="stage"><div id="trace">${traceSVG(trace, { width: 1088 })}</div><div id="tip" role="tooltip" hidden></div></div><ul id="ticker"></ul></div>
</section>
<section>
<h2>Static files</h2><p>The same two figures as files. Each plays once, then holds.</p>
<div class="multi files">${img('architecture', 'How agents coordinate through klatch')}${img('trace', 'One run as a timeline')}</div>
</section>
</main>
<script>
document.documentElement.classList.add('js');
const DATA=${JSON.stringify({ trace }).replaceAll('<', '\\u003c')};
${lib}
${read('app.js')}
</script></body></html>
`);
console.log('wrote architecture-light.svg, architecture-dark.svg and page/index.html');
