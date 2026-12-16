# livepdf

A small PDF viewer that reloads when the file changes. I wrote it for
Typst documents. Typst live preview scrolled badly for me, and the other
viewers lagged or stopped rendering during edits.

Pages are drawn by [hayro](https://github.com/LaurenzV/hayro) and shown
with wgpu. A reload takes about 20 ms.

## Run

    nix run . -- doc.pdf

From a clone, that is. Or build it with `cargo build --release`.

To let it run `typst watch` for you and show compile errors in a banner:

    livepdf doc.pdf --typst main.typ

Put extra `typst watch` options after `--`.

## Keys

Press `?` in the viewer for the full list. The main ones:

| Key | Action |
| --- | --- |
| `j` `k` `d` `u` `Space` | Scroll |
| `gg` `G` | Top, bottom |
| `b` Backspace, back mouse button | Back to where you were |
| `:` then a number | Go to a page |
| `/` `n` `N` | Search |
| `t` | Fuzzy-find a heading |
| `f` | Follow a link with the keyboard |
| `o` | Outline sidebar |
| `0` `a` | Fit width, fit page height |
| `s` | Two pages side by side |
| `y` | Copy the selection |
| `P` `R` | Print, show in Finder |

In fit-page mode, `j` and `k` move one page at a time.

## Remembers

Scroll position, zoom, sidebar, and window size and monitor. Positions
are per file. State lives in `~/Library/Application Support/livepdf` on
macOS and `~/.local/state/livepdf` on Linux.

## License

MIT or Apache-2.0, at your option. See `LICENSE-MIT` and
`LICENSE-APACHE`. The embedded font is Inter (OFL). See
`assets/Inter-LICENSE.txt`.
