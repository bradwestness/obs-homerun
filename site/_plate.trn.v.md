# obs_homerun_site

Pure-Terrane static site generator for **[obshomerun.westness.cc](https://obshomerun.westness.cc)**
powered by **Slipform** (`ext/slipform/{markdown,highlight,blog}`), **Tarmac** (`views/*.trn.html`),
and a pure-Terrane browser WebAssembly controller (`client/`, `Only: alloc, dom`) — zero Zola,
zero Node.js, zero hand-written UI JavaScript.

## Permissions
- Only: `alloc, io, fs, dom`

## Dependencies
- `std` (allow: `alloc, io, fs`)
- `ext/slipform` (allow: `alloc`)
- `ext/browser` (allow: `alloc, dom`)

## Entrypoint
- `main`

## Limits
- Wasm size: <= 256 KB
- Memory: <= 64 MB
- Fuel: <= 200,000,000
- Max fn params: <= 10
- Max fn branches: <= 35
- Max file lines: <= 500
- Overflow: checked
