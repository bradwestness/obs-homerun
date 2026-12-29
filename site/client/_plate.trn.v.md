# obs_homerun_client

Pure-Terrane, Z3-verified browser WebAssembly controller (`Only: alloc, dom`) powering all
client-side interactivity on **`obshomerun.westness.cc`** via `ext/browser/{js,dom,ux,device}`
and `terrane.boot.mjs` — zero hand-written UI JavaScript:
- 3-way system-aware living room lighting switcher (`#theme-toggle`, `matchMedia`, `localStorage`)
- Interactive retro woodgrain CRT TV controller (VHF/UHF dials, power toggle, rabbit ears wiggle,
  CRT static bursts, CLICKER-84 remote with IR LED + LAMP theme button, VHS rewind, NES controller)
- One-click clipboard copy for the hero Docker command (`#copy-docker-btn`) and doc code blocks
  (`.doc-content .code-copy`)

## Permissions
- Only: `alloc, dom`

## Dependencies
- `std/core` (allow: `pure`)
- `std/alloc` (allow: `alloc`)
- `ext/browser` (allow: `alloc, dom`)

## Entrypoint
- `main::mount`

## Limits
- Wasm size: <= 64 KB
- Memory: <= 2 MB
- Fuel: <= 2,000,000
- Max fn params: <= 10
- Max fn branches: <= 35
- Max file lines: <= 450
- Overflow: checked
