# obs_homerun_client/tv

Pure-Terrane interactive retro CRT television and 1980s living room carpet prop controller
(`Only: alloc, dom`) for the OBS HomeRun homepage.

## Permissions
- Only: `alloc, dom`

## Dependencies
- `std/core` (allow: `pure`)
- `std/alloc` (allow: `alloc`)
- `ext/browser` (allow: `alloc, dom`)

## Limits
- Wasm size: <= 48 KB
- Memory: <= 1 MB
- Fuel: <= 1,000,000
- Max fn params: <= 10
- Max fn branches: <= 35
- Max file lines: <= 450
- Overflow: checked

## Behavior

### `wrap_channel_idx(idx: int) -> int`

Wraps any integer channel index modulo 3 into `[0, 2]` (`0 = CH 1.1`, `1 = CH 3`, `2 = CH 4`).

- Returns `result >= 0 and result < 3`

| idx | returns |
| --- | --- |
| 0 | 0 |
| 3 | 0 |
| -1 | 2 |
| 4 | 1 |

### `channel_id_to_idx(ch_id: int) -> int`

Maps a broadcast channel number (`1`, `3`, `4`) to its zero-based channel index (`0`, `1`, `2`),
or `-1` if unknown.

- Returns `result >= -1 and result <= 2`

| ch_id | returns |
| --- | --- |
| 1 | 0 |
| 3 | 1 |
| 4 | 2 |
| 99 | -1 |

### `format_deg(angle: int) -> bytes`

Formats a clamped `[0, 359]` rotation angle as a CSS `<deg>deg` string (e.g., `"67deg"`).

- Returns `len(result) >= 4`

| angle | returns |
| --- | --- |
| 0 | "0deg" |
| 67 | "67deg" |
| 359 | "359deg" |

### `mount_tv() -> unit`

Wires the retro CRT TV dials, power button, rabbit ears antenna, CLICKER-84 remote, VHS rewind
prop, and NES controller when `#retro-tv` is present in the document.

- Unchecked: `browser DOM event listeners and timers host FFI`
