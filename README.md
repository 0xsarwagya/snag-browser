# snag

A small web browser written from scratch in Rust: its own HTTP client, HTML
parser, CSS engine, layout and painter. Text is drawn with Core Text and the
window comes from [minifb](https://crates.io/crates/minifb), so it runs on OS X.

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

## What does not

JavaScript, images, floats, positioning and flexbox. Pages still read fine
without them more often than you would think.
