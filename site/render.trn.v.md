# obs_homerun_site/render

Pure, Z3-verified (`Only: alloc`) SEO metadata, Schema.org JSON-LD, Lucide icon shortcode
expansion, documentation card, and `sitemap.xml` renderers for `obshomerun.westness.cc`.

## Permissions
- Only: `alloc`

## Dependencies
- `std` (allow: `alloc`)
- `ext/slipform` (allow: `alloc`)

## Limits
- Wasm size: <= 64 KB
- Memory: <= 4 MB
- Fuel: <= 20,000,000
- Max fn params: <= 10
- Max fn branches: <= 35
- Max file lines: <= 450
- Overflow: checked

## Behavior

### `json_escape(s: bytes) -> bytes`

Escapes `"`, `\`, `<`, and control whitespace for safe embedding inside JSON-LD string literals.

- Returns `len(result) >= len(s)`

| s | returns |
| --- | --- |
| "OBS HomeRun" | "OBS HomeRun" |
| "a\"b" | "a\\\"b" |

### `render_json_ld_app() -> bytes`

Renders the Schema.org `SoftwareApplication` JSON-LD object for OBS HomeRun.

- Returns `len(result) >= 64`

### `render_json_ld_article(title: bytes, desc: bytes, url: bytes) -> bytes`

Renders a Schema.org `TechArticle` JSON-LD object for a documentation page.

- Returns `len(result) >= 64`

### `render_seo_html(title: bytes, desc: bytes, url: bytes, is_article: bool, json_ld: bytes) -> bytes`

Renders `<title>`, meta description, canonical link, OpenGraph, Twitter Card, and JSON-LD tags.

- Returns `len(result) >= 32`

### `expand_icon_shortcodes(raw_md: bytes) -> bytes`

Replaces Zola `{{ <icon name="..." /> }}` shortcodes in Markdown with safe placeholders prior to
CommonMark/GFM compilation.

- Returns `len(result) >= 0`

| raw_md | returns |
| --- | --- |
| "plain" | "plain" |
| "{{ <icon name=\"lightbulb\" /> }} Tip" | "@@ICON_LIGHTBULB@@ Tip" |
| "{{ <icon name=\"alert-triangle\" /> }} Warn" | "@@ICON_ALERT_TRIANGLE@@ Warn" |

### `hydrate_icon_placeholders(html: bytes) -> bytes`

Replaces icon placeholders in rendered HTML with crisp inline Lucide SVGs.

- Returns `len(result) >= 0`

| html | returns |
| --- | --- |
| "<p>ok</p>" | "<p>ok</p>" |
| "a@@ICON_LIGHTBULB@@b" | "a<svg class=\"icon\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M15 14c.2-1 .7-1.7 1.5-2.5 1-.9 1.5-2.2 1.5-3.5A6 6 0 0 0 6 8c0 1 .2 2.2 1.5 3.5.7.7 1.3 1.5 1.5 2.5\"/><path d=\"M9 18h6\"/><path d=\"M10 22h4\"/></svg>b" |

### `render_doc_card(href: bytes, title: bytes, desc: bytes) -> bytes`

Renders one documentation card `<a class="link-card">` for `/docs/`.

- Returns `len(result) >= 16`

### `render_sitemap_xml(urls_nl: bytes) -> bytes`

Renders a complete `sitemap.xml` document from newline-delimited canonical URLs.

- Returns `len(result) >= 32`

### `extract_html_ids(page_slug: bytes, html: bytes) -> bytes`

Scans rendered `html` for `id="..."` attributes and emits tab-delimited `<page_slug>\t<id>\n`
rows suitable for `ext/slipform/site_index::ssg_check_links`.

- Returns `len(result) >= 0`

| page_slug | html | returns |
| --- | --- | --- |
| "Home" | "<section id=\"quick-start\"><h2 id=\"config\">Hi</h2></section>" | "Home\tquick-start\nHome\tconfig\n" |
| "docs/guide" | "<p>no ids</p>" | "" |
