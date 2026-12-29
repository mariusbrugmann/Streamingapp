# The look of the app

**Why:** the first interface was a template. The app should have a look of its own, belong on the user's PC, and be recognisably of one family with [AI Rewriter](https://github.com/mariusbrugmann/ai-rewriter). Everything the [interface breakdown](2026-12-24-ui-ux-breakdown.md) lists stays, by keyboard too.

## Approaches

| Approach | Trade-off |
|---|---|
| **Rearrange Home, the title page and the player, and recolour everything** (chosen by the owner) | More work; gives the app its own character |
| Recolour only | Quick; keeps the layout of the template |

Colours are worked out in the page from one accent, not in Rust: the page can then be checked in a browser with any accent.

## Decided

- **Colour:** AI Rewriter's rules (`src/theme.rs` there): the accent as Windows reports it, moved lighter or darker until text on it has a contrast of 4.5; a hint of it in the backgrounds; light and dark mode; changes at once when Windows does. Green and red keep their meanings. Without an accent, its violet `#7c5cff`.
- **The player and YouTube are always dark.** Controls stand on something solid, because blur may not work over video.
- **Home** opens with what was watched last: a band in full accent across the window, with the poster, a large Resume, and how far it is along the band's lower edge. It is the one bold element. Other titles to go on with follow as posters. With nothing to go on with, Home starts with the lists.
- **Title page:** the artwork is shown properly and fades into the page. A source is a compact row that opens for the rest. What addons answered takes one line, which opens too.
- **Player:** the controls are a floating rounded bar, with the accent on the timeline.
- **Other pages:** Windows-like switches, settings in rows, fewer grey buttons. Up, Down, Configure, Check again and Remove of an addon move into a menu.
- **Font:** Segoe UI Variable, as in Windows.

## Calls made while writing this

- Each source keeps a play button in its row, so playing one still takes a single click. The rest of the row opens it. Test is inside.
- An addon that fails is named in the line with Retry; several are counted. The list only opens by itself when nothing was found and all failed, because it would move what is below.
- When a title has no artwork, the page starts with its name.
- No setting for the colour or for light and dark: Windows has them.

## Not included

A new icon, new features, and choosing colours in the app.
