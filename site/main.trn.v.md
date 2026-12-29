# obs_homerun_site/main

Pure-Terrane Slipform + Tarmac static site generator entrypoint for `obshomerun.westness.cc`.

Supports optional CLI flags:
- `--out <dir>` (output directory; defaults to `public`)

## Permissions
- Only: `alloc, io, fs`

## Dependencies
- `std` (allow: `alloc, io, fs`)
- `ext/slipform` (allow: `alloc`)
- `ext/browser` (allow: `alloc`)

## Limits
- Wasm size: <= 256 KB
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
returning `0` on success.

- Returns `result == 0 or result == 1`
