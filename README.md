# snag

A small web browser written from scratch in Rust: its own HTTP client, HTML
parser, CSS engine, layout and painter. Text is drawn with Core Text, images are
decoded with ImageIO, scripts run in JavaScriptCore and the window comes from
[minifb](https://crates.io/crates/minifb), so it runs on OS X.

## Build

Needs Rust 1.9 or newer.

```
cargo build --release
./target/release/snag https://news.ycombinator.com/
```

Render a page to an image without opening a window:

```
./target/release/snag --screenshot page.ppm http://example.com/
```

## Keys

| Key | Action |
| --- | --- |
| Click a link | Follow it |
| Click a text field | Type into it; Enter submits its form, Esc leaves it |
| Click a checkbox, radio button or its label | Toggle it |
| Click the address bar or Cmd+L | Type an address or a search |
| Enter | Go |
| Backspace or Cmd+Left | Back |
| Cmd+Right | Forward |
| Cmd+R | Reload |
| Arrows, Space, Page Up/Down, Home, End | Scroll |
| Esc | Cancel typing, or quit |

## What works

- HTTP/1.1 and HTTPS (Secure Transport), redirects, chunked bodies, `file://`
- Tolerant HTML parsing with implied end tags and entities
- CSS from `<style>`, `<link rel=stylesheet>` and `style=""`: type, class, id and
  descendant selectors, specificity, `!important`, inheritance
- Block and inline layout, margins, padding, borders, backgrounds, lists,
  `<pre>`, table rows, simple form fields
- `position: relative`, `absolute` and `fixed`; `float` and `clear`
- Flexbox rows and columns with wrap, grow, gap, `justify-content` and
  `align-items`; `inline-block`
- Images in any format ImageIO reads, sized by attributes, CSS and `max-width`
- JavaScript in JavaScriptCore:
  - inline, external and later-added scripts, with a 5 second limit per run
  - a DOM with constructors, CSS3 selectors, `dataset`, `classList`, `style`,
    `innerHTML`, events that bubble, layout boxes and scrolling
  - `fetch` and `XMLHttpRequest` on background threads
  - `location`, `history.pushState` and `popstate`, sharing the Back and
    Forward buttons with ordinary links
  - `URL`, `atob`/`btoa`, `TextEncoder`, `performance`, observers and
    `DOMParser`
- Forms: typing, checkboxes and radios, submission by GET or POST
- `#fragment` links scroll in place; stylesheets and images added by scripts
  are loaded and applied

## What does not

Grid, transforms, web fonts, `<canvas>`, `<details>`, cookies and storage that
outlive the tab, and `:hover`.
