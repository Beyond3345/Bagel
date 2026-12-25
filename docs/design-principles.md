# Design principles in Bagel

The owner's UI principles (global instructions, December 2026) are a checklist to weigh, not to
apply everywhere. Bagel is a desktop tool used daily, so the bar for motion is high: it has to
confirm something or keep the eye on the right thing, it has to be short, and it must never
delay input. This file records which principles Bagel uses, where, and which it leaves out.

The motion helpers are in `crates/app/src/motion.rs`. All motion goes through GPUI's animation
APIs, which skip straight to the end when the system's reduced-motion switch is on. The kit reads
that switch at launch on macOS, Windows and Linux.

## Motion and feedback

| Principle | In Bagel | Where |
|---|---|---|
| Follow reduced motion | **Yes, always.** It comes free from the kit; no motion is drawn by hand. | everywhere |
| Pulse to confirm | **Yes, for deliberate actions that change a status.** The item's icon pops once (scale 1 → 1.25 → 1, 180 ms), only on the row that was acted on, never on page load. | Mark done / Undo, Mark submitted, ticking a step, a newly added assessment or deadline |
| Expand the same element | **Yes, where the edit happens in place.** The edit panel opens under the header it belongs to, with a reveal, so the eye stays on the item. | course, project and assessment edit panels; the remove question |
| Reveal with masks | **Yes.** Panels and groups open with a clipped reveal (the kit's `MotionReveal`), not a plain fade. They open with motion and close instantly, so closing never waits. | the edit panels above; collapsible groups (Library, CV) |
| Crossfade icons with a blur | **No.** GPUI can't blur an icon. The collapsible chevron stays a plain swap, because it is used too often to animate (see Frequency of use). | — |
| Rubber band past the edge | **Yes, on macOS**, where every native list does it. Windows and Linux stop at the edge, as their own apps do (Jakob's law). Page scroll areas use the kit's `overflow_y_scrollbar`, which also adds a thin overlay scrollbar. | course, assessment, projects, references, settings and folder import pages (Library and CV's split panes still stop hard: their scroll switches with the layout) |
| Stage the focus | **Already.** The command palette dims the page behind it. Inline confirmations stay inline, with nothing dimmed. | palette |
| Popovers float | The date picker floats over the page under its button (above it when there's no room below) and never pushes the form apart. A click outside closes it. | `calendar::popover` |
| Snappy timing, eased | **Yes.** One duration, `BASE` (180 ms), with ease-out, never linear. Hover and navigation stay instant. | `motion.rs` |
| Classic animation principles | **No.** Bagel is a tool, not a playful product. | — |

## Usability laws

| Principle | In Bagel | Where |
|---|---|---|
| Fitts's law | **Yes.** Every click target is at least 28 × 28 pt (macOS's control size; desktop pointers don't need 44). Icon-only buttons get a minimum size, and text actions in tables get padding and a hover background, so the hit area is larger than the drawn text. | `ui::button` / `ui::ghost` with no label; `ui::text_action` |
| Hick's law | **Already.** Settings is grouped into eight sections with search. Assessment kinds are guessed from the title, so the seven-option kind row rarely needs a click. | — |
| Miller's law | **Already.** Courses are chunked by year and term, Today by what's next, and the import into five steps. | — |
| Doherty threshold (0.4 s) | **Yes.** Database reads are in-process SQLite, well under the limit. Folder work (the Lectures and Tutorials shelves, Continue working) runs when the page opens, not on every frame, and the walk is capped. Sync and update checks run in the background. | — |
| Postel's law | **Yes, for dates.** A due date can be typed as `2026-12-11`, `2026/12/11`, `2026-1-5`, `11 Dec 2026`, `11 December`, `Dec 11` or `11 Dec` (the next 11 December), with an optional time (`9:30`, `09:30`, `23.59`, `5pm`), a weekday in front, or as `2026年12月11日`. Slashed day/month forms (`11/12`) are refused, because 11/12 means a different day in Hong Kong and the US; the error says which forms work. Dates are always shown the same way. | `bagel_core::dates::parse_due` |
| Jakob's law | **Yes.** ⌘, (Ctrl+, elsewhere) opens Settings, as in every Mac app, alongside ⌘K for the palette. Section labels no longer show a chevron, because a chevron means "click to fold" and these labels don't fold. | `main.rs`, `ui::label` |
| Frequency of use | **Yes.** Navigation, tabs, hover and selection are instant. Motion is only for things done a few times a day: changing a status or opening an edit panel. | — |

## Always

- Reduced motion is honoured, through the kit.
- Animations never block input: a pop or reveal draws over the final state, and clicks land on
  the real element during the motion.
