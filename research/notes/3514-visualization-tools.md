Figures for the README and a web page: figure tools compared (2027-01-01, ticket #3514)

Two figures were built with each candidate: how agents coordinate through klatch, and an execution trace (a lane per
agent with posts, direct messages, asks and claims over time). All trace data is synthetic. The sources and the gallery
were made outside the repository; only our own generator is committed, in `design/figures/` (see "Outcome").

### What a GitHub README allows

- GitHub sanitizes Markdown HTML, removing `script` tags, inline styles and `class` and `id` attributes (the
  `github/markup` README). So no web component and no interactivity.
- `<picture>` is supported (GitHub docs, basic writing and formatting syntax).
- A file on raw.githubusercontent.com is served with `default-src 'none'; style-src 'unsafe-inline'; sandbox` (checked
  with a header request on a public SVG): CSS inside the file applies, scripts and outside fonts or files do not.
- Markdown renders a `mermaid` code block as a diagram (GitHub docs, creating diagrams).
- Locally, CSS animation inside an SVG shown as an image ran in Chromium and WebKit. WebKit did not pass
  `prefers-color-scheme` into the image, Chromium did. Two files chosen by `<picture>` switched in both.

### Results

Sizes are the raw SVG or script bundle (light variant). "Text" is the smallest font in CSS pixels when the figure is
scaled to 343 wide, a phone's column. "-" means the figure was not built because the tool has no layout for it.

| Tool (version, licence) | Architecture | Trace | Text | Dark | Animation | Needs at view time |
|---|---|---|---|---|---|---|
| Script writing SVG (no dependency) | 3.9 KB | 6.1 KB | 9.3 | yes | CSS, as written | nothing |
| Mermaid 12.4.1 (MIT) | 22 KB | 36 KB, no time axis | 10.2, 5.2 | a theme | edge CSS only | nothing as SVG; GitHub renders the source |
| D2 0.5.2 (MPL-2.0) | 12 KB | 27 KB, no time axis | 8.5, 6.1 | in one file | animated edges | nothing |
| Graphviz via viz-js 3.32.0 (wrapper MIT) | 8.8 KB | - | 13.8 | by attributes | none | nothing |
| Observable Plot 0.6.19 (ISC) | - | 6.0 KB | 7.1 | currentColor plus added CSS | none | nothing |
| Vega-Lite 6.6.0, Vega 6.5.0 (BSD-3) | - | 18 KB | 8.1 | a config per theme | none | nothing |
| D3 7.9.2 (ISC) | - | 5.2 KB | 9.3 | added CSS | none unless written | nothing |
| ECharts 6.1.0 (Apache-2.0) | 8.5 KB, placed by hand | 11 KB | 9.3 | a theme | built-in CSS, see below | nothing |
| Custom elements (no dependency) | 7.6 KB bundle for both | same bundle | as the SVG | yes | play and scrub | a script |
| Lit 3.3.3 (BSD-3) | 24 KB bundle for both | same bundle | as the SVG | yes | play and scrub | a script |

What building them showed:

- Mermaid and D2 draw the architecture from a short source, which is the easiest form to edit. Their layout placed the
  boxes less clearly than a fixed layout: rows inside the store are ragged, and a wake edge drawn as a second edge
  moved the session to the bottom (drawn as one two-way edge it did not).
- Their only form for a trace is a sequence diagram: order without time, so claim length and idle gaps disappear, and
  the text is too small to read on a phone.
- Plot is the shortest way to a trace (one mark per event kind, arrows included). It has no node and edge layout.
- Vega-Lite draws a direct message as a straight rule, and the dark variant needed a config of its own.
- D3 gives no layout for either figure here that hand coordinates do not, so it is hand-written SVG with more code.
- ECharts with its animation on rendered broken symbols when the SVG was shown as an image: scatter points were missing
  and graph nodes misplaced. With `animation: false` both were correct. The cause was not investigated.
- A Lit class field over a reactive property silently stopped updates; the fix is to assign it in the constructor.
- A second run produced identical bytes for every tool's output.

Reduced motion: opened directly, the script-written and D2 files stop moving. Shown as an image in headless Chromium with
the setting emulated, they kept moving; a real OS setting was not tried.

### WebAssembly and Rust tools (added 2027-01-01)

Two uses, which differ for the README. At build time a tool (WASM or native) runs in a generator and writes a static
SVG, which the README can show. At run time the page downloads the WASM and runs it, which needs a script, so a README
cannot (GitHub removes `script` tags, and an SVG shown as an image runs none).

Build time, light variant, same two figures ("-" means the tool has no sensible way to draw it):

| Tool | Architecture | Trace | Text at 343 | Notes |
|---|---|---|---|---|
| Graphviz, `@hpcc-js/wasm-graphviz` 1.32.2 (Apache-2.0) | 8.8 KB | - | 13.8 | same picture as viz-js from the same source |
| Pikchr, `pikchr-js` 0.1.4 (0BSD) | 6.4 KB | 7.5 KB | 6.8, 6.5 | both figures; dark mode is a flag; coordinates by hand or PIC's relative placing |
| Svgbob, `svgbob-wasm` 1.0.0 (Apache-2.0, 2022) | 6.3 KB | - | 14 | ASCII art in the source; a time axis in characters would round events to columns |
| Typst with CeTZ 0.4.2, `typst.ts` 0.7.0 native compiler (Apache-2.0) | 179 KB | 103 KB | about 7.9 | text becomes glyph outlines: large, not selectable; the package is fetched from the Typst registry |
| plotters 0.3.7 (Rust) | 6.5 KB | 6.5 KB | 8.1 | both figures; no curve or dash for SVG paths used here, so both were drawn by hand |
| mermaid-rs-renderer 0.3.1 (Rust) | 7.0 KB | 25 KB, no time axis | 6.8, 5.2 | read `a["x"] ~~~ b["y"]` wrongly and printed the source inside boxes |
| merman 0.14.0 (Rust) | 5.2 KB | 18 KB, no time axis | 8.5, 5.2 | drew the same Mermaid source correctly, with no browser |

Run time. Payload is what the page must download; time is import to first trivial figure in headless Chromium on the
development machine, from local files, three runs, so it leaves out the network:

| Tool | Raw | gzip -9 | Load | Can draw the figures |
|---|---|---|---|---|
| Pikchr | 156 KB | 55 KB | 19 to 25 ms | both |
| Svgbob | 460 KB | 154 KB | 35 to 42 ms | architecture |
| Graphviz, viz-js | 1.5 MB | 490 KB | 69 to 99 ms | architecture |
| Graphviz, hpcc | 830 KB | 643 KB | 82 ms | architecture |
| D2 | 6.5 MB | 4.9 MB | 612 to 688 ms | both, trace without time |
| Typst web compiler and renderer | 29 MB | 11 MB | not measured | both (not run in a browser) |
| Rerun web viewer 0.47.0 (MIT) | 76 MB | 19.5 MB | 22 to 23 s, software GPU | both |
| vegafusion-wasm | 18.5 MB | 4.8 MB | not measured | neither by itself: it transforms data for Vega |
| Perspective (server, viewer, client WASM) | 5.4 MB | 5.4 MB | not measured | neither: a pivot table and its charts |

- Rerun is the only one with a replay timeline built in, and it showed the trace well from a recording made with the
  Python SDK. Its graph view laid the architecture out with overlapping boxes. The viewer reports usage data unless
  turned off; outside requests were blocked in this test.
- egui was not built: it draws to a canvas, gives no SVG, and needs the `wasm32-unknown-unknown` target, which is not
  installed and is a change to the machine's toolchain. For scale only, its public demo's WASM is 12.1 MB (4.6 MB
  compressed).
- charming was not built: it writes ECharts options from Rust and draws with ECharts, so its output is the ECharts row.
  Its server rendering embeds a JavaScript runtime.
- Typst's time to first figure natively was 1.3 s with the package already fetched, then under 0.1 s.

The recommendation does not change. A run-time WASM renderer costs more to download than these two figures are, and at
build time the dependency-free script already produces the smallest adaptive output. If the generator should move into
this Rust repository, writing the same SVG strings from Rust is a better fit than plotters. Pikchr is the one to
consider for hand-written diagrams in other documents, and merman if Mermaid is ever rendered without a browser.

### Recommendation

- README: the script that writes SVG. It is the smallest, needs no dependency, draws both figures including a real time
  axis, and the layout does not move when a label changes. The cost is that positions are edited by hand.
- Web page: a custom element wrapping the same script's output, so one data source serves both. Lit added size and
  nothing these two figures need.
- A small diagram inside some other Markdown document: a `mermaid` block, which needs no file.

### Outcome (2027-01-01)

The owner chose a design: our own hand-written SVG from one script, restyled after an audit with Hallmark's checks
(a third-party design checklist and lint; nothing of it was installed). It replaced the first prototype figures.

- `design/figures/` holds the renderer, the page source, the scripted-data recorder and its recording.
  `node design/figures/build.mjs` rebuilds the README files and the interactive page; no dependencies.
- `README.md` shows the six-step architecture figure, light and dark through `<picture>`. No replay or chart is in it.
- The interactive replay is built into `design/figures/page/`, which is not committed. There is no web page yet.
- Fonts are neither committed nor embedded. The figures name the theme faces and fall back to system fonts.
- No benchmark charts: only some M0 pass counts are recorded in the repository (`RESEARCH-NOTES.md`), not the per-run
  records the charts were drawn from.
- All run data shown is scripted. A replay of a real run still needs an exporter from room history.

### Not checked

- The README on github.com was not yet rendered when this was written.
- Firefox, real Safari, a real phone and screen readers.
- The Typst web compiler, vegafusion and Perspective in a browser; any run-time load over a real network or with a GPU.
- The trace from real run data: it needs an exporter from room history, with names and message text removed.
