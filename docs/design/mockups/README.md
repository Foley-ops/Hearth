# Mockups

These ten files are the approved screen designs. Live canvas (owner's private link): https://claude.ai/artifact/TPZcsiXSAgo3FGW97YCqMn

| File | Screen | Route |
|---|---|---|
| `Main.dc.html` | Week planner (working drag and drop) | `/week` |
| `Today.dc.html` | Today dashboard | `/today` |
| `Gradebook.dc.html` | Gradebook + lessons panel | `/gradebook` |
| `Compliance.dc.html` | Compliance, with the live program-window card | `/compliance` |
| `Books.dc.html` | Books: textbooks + reading log | `/books` |
| `AssignmentBuilder.dc.html` | Assignment builder from textbook structure | `/books/textbooks/:id/builder` |
| `Library.dc.html` | Library: materials + research | `/library` |
| `StudentWeb.dc.html` | Student portal, desktop browser | `/student/*` (desktop) |
| `StudentTablet.dc.html` | Student portal, tablet, younger student (1180×820) | `/student/*` (tablet, simplified) |
| `KidPortal.dc.html` | Student portal, phone (390×844) | `/student/*` (phone) |

## How to read them

They are Design-canvas component files, not standalone pages; they need the canvas runtime to render. Read them as source:

- The markup between `<x-dc>` and `</x-dc>` is the layout, with every style inline. Copy, spacing, colors, radii and sizes are exact.
- `{{name}}` holes are filled from `renderVals()` in the `<script type="text/x-dc">` block at the bottom.
- `<sc-for list="{{items}}" as="item">` repeats; `<sc-if value="{{flag}}">` shows conditionally.
- `class Component extends DCLogic` holds the sample data (in the constructor and `renderVals()`) and the behavior (click, drag, input handlers via `setState`). It shows how each interaction should feel; reimplement the behavior in React against real data.
- The data inside the mockups is sample data (placeholder students "Eli" and "June"). Never ship it as real content.

`../UI_SPEC.md` describes every screen in words and `../tokens.json` holds the design tokens.
