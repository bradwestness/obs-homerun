# obs_homerun_client/main

Pure-Terrane browser WebAssembly entrypoint (`Only: alloc, dom`) for `obshomerun.westness.cc`.

## Permissions
- Only: `alloc, dom`

## Dependencies
- `std/core` (allow: `pure`)
- `std/alloc` (allow: `alloc`)
- `ext/browser` (allow: `alloc, dom`)

## Limits
- Wasm size: <= 64 KB
- Memory: <= 2 MB
- Fuel: <= 2,000,000
- Max fn params: <= 10
- Max fn branches: <= 35
- Max file lines: <= 450
- Overflow: checked

## Behavior

### `trim_ws(s: bytes) -> bytes`

Trims leading and trailing ASCII whitespace (`<= 0x20`) from `s`.

- Returns `len(result) <= len(s)`

| s | returns |
| --- | --- |
| "  docker run  " | "docker run" |
| "" | "" |

### `mount() -> unit`

Mounts the system-aware living room lighting toggle, the interactive retro CRT TV & carpet props
on the homepage, the hero Docker command copy button, and clipboard copy buttons on doc code
blocks.

- Unchecked: `browser DOM event listeners and clipboard host FFI`
