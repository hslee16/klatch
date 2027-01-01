Figures for the README and a web page: ten tools compared (2027-01-01, ticket #3514)

Two figures were built with each candidate: how agents coordinate through klatch, and an execution trace (a lane per
agent with posts, direct messages, asks and claims over time). All trace data is synthetic. The sources and the gallery
were made outside the repository; only the recommended generator is committed, in `design/figures/`.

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

### Recommendation

- README: the script that writes SVG. It is the smallest, needs no dependency, draws both figures including a real time
  axis, and the layout does not move when a label changes. The cost is that positions are edited by hand.
- Web page: a custom element wrapping the same script's output, so one data source serves both. Lit added size and
  nothing these two figures need.
- A small diagram inside some other Markdown document: a `mermaid` block, which needs no file.

Use in the README once chosen:

```html
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="design/figures/architecture-dark.svg">
  <img src="design/figures/architecture-light.svg" alt="How agents coordinate through klatch" width="480">
</picture>
```

### Not checked

- Nothing was rendered on github.com itself, including whether `<picture>` there follows the GitHub theme or the system's.
- Firefox, real Safari, a real phone and screen readers.
- The trace from real run data: it needs an exporter from room history, with names and message text removed.
