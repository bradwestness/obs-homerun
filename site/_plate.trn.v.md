# obs_homerun_site

Pure-Terrane static site generator for **[obshomerun.westness.cc](https://obshomerun.westness.cc)**
powered by **Slipform 1.2** (`ext/slipform/{markdown,highlight,site_index,serve}`), **Tarmac 1.2**
(`## Models` + `views/*.trn.{html,xml}` with `@each ... @empty` and `default(...)`), and a
pure-Terrane browser WebAssembly controller (`client/`, `Only: alloc, dom`) with build-time
internal link & `#anchor` auditing (`ssg_check_links`) and `--serve` live-reload preview
(`slipform_serve`) — zero Zola, zero Node.js, zero hand-written UI JavaScript.

## Permissions
- Only: `alloc, async, clock, fs, io, net, rng, dom`

## Models

### `DocCard`
- `href: string`
- `title: string`
- `desc: string`

## Dependencies
- `std` (allow: `alloc, async, clock, fs, io, net, rng`)
- `ext/slipform` (allow: `alloc, async, clock, fs, io, net, rng`)
- `ext/browser` (allow: `alloc, dom`)

## Entrypoint
- `main`

## Limits
- Wasm size: <= 768 KB
- Memory: <= 64 MB
- Fuel: <= 200,000,000
- Max fn params: <= 10
- Max fn branches: <= 35
- Max file lines: <= 500
- Overflow: checked
