# obs_homerun_site/main

Pure-Terrane Slipform 1.2 + Tarmac 1.2 static site generator entrypoint for `obshomerun.westness.cc`.

Supports optional CLI flags:
- `--out <dir>` (output directory; defaults to `public`)
- `--serve` (start zero-Node live-reload preview server on `127.0.0.1` via `ext/slipform/serve::slipform_serve`)
- `--port <N>` (preview server port when `--serve` is set; defaults to `8080`)

## Permissions
- Only: `alloc, async, clock, fs, io, net, rng`

## Dependencies
- `std` (allow: `alloc, async, clock, fs, io, net, rng`)
- `ext/slipform` (allow: `alloc, async, clock, fs, io, net, rng`)
- `ext/browser` (allow: `alloc`)

## Limits
- Wasm size: <= 768 KB
- Memory: <= 64 MB
- Fuel: <= 200,000,000
- Max fn params: <= 10
- Max fn branches: <= 35
- Max file lines: <= 450
- Overflow: checked

## Behavior

### `main(args: string) -> int`

Builds the complete OBS HomeRun static site (`index.html`, `/docs/`, `/docs/<slug>/`, `404.html`,
`sitemap.xml`, `wasm/terrane.boot.mjs`, and static assets) into `public/` (or `--out <dir>`),
audits all internal links and `#anchor` fragments across rendered pages via
`ext/slipform/site_index::ssg_check_links` (failing with exit code `1` on any broken link), and
optionally launches the live-reload preview server when `--serve` is passed. Returns `0` on
success or `1` on error.

- Returns `result == 0 or result == 1`
