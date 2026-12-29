# obs_homerun_site/tests/site_suite

Native unit test suite for `obs_homerun_site` (`Only: alloc`) verifying SEO metadata, JSON-LD
escaping, Lucide icon shortcode expansion & hydration, documentation cards, `sitemap.xml`, and
Slipform Markdown rendering.

## Permissions
- Only: `alloc`

## Dependencies
- `std` (allow: `alloc`)
- `ext/slipform` (allow: `alloc`)
- `obs_homerun_site` (allow: `alloc`)

## Limits
- Wasm size: <= 128 KB
- Memory: <= 8 MB
- Fuel: <= 50,000,000
- Overflow: checked

## Tests

### `test_render_seo_and_cards() -> bool`

Verifies SEO tags, JSON-LD escaping (`TechArticle` & `SoftwareApplication`), documentation cards,
and `sitemap.xml` generation.

### `test_markdown_and_icons() -> bool`

Verifies Lucide icon shortcode expansion/hydration, TOML `+++` frontmatter parsing, Slipform
Markdown code blocks + heading anchors, and `<script>` escaping.
