# One style for the demo pages

Written on 2026-12-26 and implemented on the same day. "Where we are" describes the pages before. What came out differently:

- The check of step 8 is a Jest test, `demo-style.test.ts`. It also measures the contrast and compares the links of the pages.
- Pane titles that repeat what the tabs say are hidden on narrow pages.
- The loader demo still turns its page black, as its bytecode does that.

## Where we are

There are seven pages in three styles:

| | Arena (`index.html`, `rust.html`) | `rust-repl.html` | Serialization playground, and three static pages in `example/` |
|---|---|---|---|
| Background | black, `#030507`, `#01060a` | `#14181f`, `#10141b` | `#f6f8fb`, `#f7f9fb`, white panels |
| Text | `#eee` | `#e6edf3` | `#152333`, `#17212b` |
| Lines | grey, half transparent | `#2b3240` | `#cbd6e2`, `#dbe4ee`, `#d8e1ea` |
| Links | `#9cf` | `#7cc4fa` | `#075e9f`, underlined |
| Radius of buttons | 999px, with a gradient | 3px, flat | 6px, flat |
| Padding of buttons | `.42em .82em` | `3px 8px` | `7px 11px` |
| Padding of pane titles | `.9em 1em` | `6px 10px` | `8px 10px`, upper case |
| Font | Aptos, Segoe UI … | system | Aptos, Segoe UI …, or system-ui |
| Size of controls | about 16px | 11px | 16px |
| Badge | orange outline, round | purple, 3px | none |
| Layout changes at | 1100px and 640px | 900px | 1120px and 640px |

- **The editor is white on all pages**, also on the dark ones, because no page sets a theme for Monaco.
- **`index.vue` and `rust.vue` have the same 580 lines of CSS**, except for the badge and one width. Their templates differ in about
  20 lines. Every change has to be made twice.
- `file-tabs.vue` has a light and a dark palette of its own, and the dark one fits neither dark page. `debugger.vue` and
  `rust-debugger.vue` have a third blue-grey one.
- Links between pages have other names on each page (`JS VM`, `Web debugger`, `Arena`), and the REPL page has no link to the examples.
- There are hardly any styles for keyboard focus.

## Decisions

- **Dark, on all pages.** Three of the four apps are dark already, and the arena needs it. The editor gets a dark theme as well.
- **The REPL page is the starting point**: flat, small radius, quiet lines. The arena keeps its own colours *inside* the canvas.
- **Values are CSS variables in one file**, `example/theme.css`. The static pages link it, and the webpack pages import it. It is
  in `example/` because that folder is published as it is.
- **No framework and no new dependency.** A few shared classes, and Vue components only where the markup is the same too.
- **No light mode for now.** With variables it would be one more block and a second editor theme, whenever somebody wants it.

## Values

| Variable | Value | For |
|---|---|---|
| `--bg` | `#14181f` | page |
| `--bg-sunken` | `#10141b` | output, editor, inputs |
| `--bg-raised` | `#1c222d` | pane titles, tabs |
| `--control`, `--control-hover` | `#2b3547`, `#334056` | buttons, selects |
| `--line`, `--line-strong` | `#2b3240`, `#3f4b61` | between panes, around controls |
| `--text`, `--text-muted` | `#e6edf3`, `#a3aebd` | |
| `--accent` | `#7cc4fa` | links, active tab, focus, prompt |
| `--ok`, `--warn`, `--error` | `#5dd39e`, `#f0b72f`, `#ff8f87` | states, breakpoints |
| `--space-1` to `--space-4` | 4, 8, 12, 16px | all padding and gaps |
| `--radius`, `--radius-round` | 4px, 999px | everything; only badges and dots |
| `--font`, `--mono` | the Aptos list; the `ui-monospace` list | |
| `--size`, `--size-small` | 13px, 12px | controls and code; labels and titles |

- Buttons and selects: 28px high, `0 10px`, one line. On touch screens (`pointer: coarse`) at least 44px.
- One button per page is the main one (Run or Start), filled with the accent colour and dark text. Kill and Reset VM get the colour of errors as text.
- Pane titles: 36px, `0 12px`, weight 600, no upper case.
- Text on each background gets a contrast of at least 4.5:1, measured by a script.
- Pages have two widths where the layout changes: 1120px and 640px.

## Steps

Each is a commit of its own, and the pages work after each.

1. **`example/theme.css`** with the variables and the shared classes: `button`, `button.primary`, `button.danger`, `select`, `input`,
   `.pane`, `.pane-title`, `.badge`, `a`, `:focus-visible`. Nothing uses it yet.
2. **REPL page**: replace its values. It should look almost as before, which shows that the variables are right.
3. **Editor and components**: a dark Monaco theme with `--bg-sunken`, highlight colours that can be read on it (yellow on white now),
   then `file-tabs`, `debugger`, `rust-debugger` and `debugger-value`. `file-tabs` loses its `dark` switch.
4. **Arena pages**: move the common CSS to `web/arena.css`, once for both, then replace the values. This removes about 500 lines.
   Merging the two templates and their logic is another task and not part of this.
5. **Serialization playground**: dark, same titles and buttons. This is the largest visible change.
6. **Static pages**: link `theme.css` and drop their own copies.
7. **One header** for the four apps: name, badge of the VM, and the same links in the same order everywhere: JS arena, Rust arena,
   Rust REPL, Serialization, Examples, GitHub. The current page is marked instead of missing.
8. **Keep it that way**: a small script for `npm test` that fails if a page or component uses a raw colour or radius outside of
   `theme.css`. The canvas in `game-canvas.vue` is exempt.

## How to check

- Screenshots of all pages before and after, at 1440, 900 and 390px wide, idle and paused in the debugger.
- By keyboard: every control can be reached and shows its focus.
- The browser tests and type checks as before. Behaviour must not change.

## Risks

| Risk | What limits it |
|---|---|
| Highlights of the debugger are hard to see on a dark editor | Step 3 changes them together with the theme, with screenshots |
| Shared rules for `button` and `input` reach into Monaco | They apply only below `.app`, and not within `.monaco-editor` |
| `example/` is served on its own, without webpack | `theme.css` is plain CSS and linked relatively |
| The arena gets less room on small screens or more | Heights are fixed values above, compared at all three widths |
