# Figures

Two figures drawn by our own code, with no dependencies: how agents coordinate through a room, and one run on a timeline.
The top-level `README.md` shows the first.

```
node design/figures/build.mjs                      # rebuild from trace.json
python3 design/figures/record.py [path/to/klatch]  # record trace.json again
```

`build.mjs` writes `architecture-light.svg` and `architecture-dark.svg` (committed) and the interactive page
`page/index.html` with its static files (not committed). The same input gives the same bytes.

| File | What it is |
|---|---|
| `render.mjs` | the renderer: data to SVG, and the theme tokens |
| `build.mjs`, `page.css`, `app.js` | the generator and the page source |
| `record.py`, `trace.json` | the scripted-data export and its last recording |

Everything shown is scripted: invented agents on an invented task, no model. `trace.json` holds no message text.

Fonts are not committed or embedded. The stacks name the theme faces first and fall back to the system fonts, so the
look depends on what the reader has installed.

No recorded benchmark charts: the per-run M0 records are not in the repository.

## Notice

The colour tokens and font stacks are adapted from the Cobalt and Console themes of Hallmark.

> MIT License
>
> Copyright (c) 2026 Hallmark contributors
>
> Permission is hereby granted, free of charge, to any person obtaining a copy
> of this software and associated documentation files (the "Software"), to deal
> in the Software without restriction, including without limitation the rights
> to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
> copies of the Software, and to permit persons to whom the Software is
> furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all
> copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
> IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
> FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
> AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
> LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
> OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
> SOFTWARE.
