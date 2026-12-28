# gonk's header bar, in groups, with a short signed-in block

Design spike (ledger #5282). It proposes how gonk's header bar is laid out: three labeled groups
of links instead of one flat row, a short signed-in block that still shows the name and the
grants, and a rule for where the next page's link goes. It changes no code, and it changes no
page's URL.

**Status.** Accepted by Brian on 2026-12-27, all twelve decisions as recommended. Build items 1 (the grouped header) and 2 (the short signed-in block, ledger #5298) are built; the workspace bar remains separate work.

The brief, from Brian on 2026-12-27: group gonk's own pages (Dashboard, Decisions, Browse,
Harness, Queue), the pages that are not gonk's (Layers, Feeds, Inquiries), and the tools (SPARQL,
Toolbox). "Signed in as…" should take much less space, but the name and the grants stay visible.

## How this was read

- **gonk** was read at `main` = `ab99a22`. The item names `ff2301b`. Between the two, #529 added
  the Decisions link beside Dashboard (`web/gonk.xsl`, 6 lines) and #506 added identity
  snapshots under `tests/`. This document uses `ab99a22`, so Decisions is already in the header.
  ikigai-ui is 0.7.0, as `Cargo.lock` pins it.
- **Today's header** was drawn from the real thing. `cargo run --example axe_site` wrote gonk's
  anonymous pages, and their `<header class="top">` matches `web/gonk.xsl:111-136` element for
  element. The signed-in parts (`#auth-who`, the Queue and Layers counts, every gated link) were
  filled in as `web/gonk.js` and `src/web.rs::nav_with` fill them for an owner.
- **The proposal** was drawn with gonk's own `tokens.css` and `gonk.css` from that build, plus
  one page-local stylesheet (section 9). It was rendered in Chrome for Testing 156.0.8078.4
  headless (Playwright 1.64.0, from Deno). The same program measured each height, checked for
  sideways scroll, walked the keyboard and ran axe-core 4.13. The program is in the pull request.
- **Not read:** ikigai-ui's own shell header (`urn:iki:ui:header:{family}`) past its template
  slot. Section 8 says where that matters.

## 1. Today's header

The order a signed-in owner sees, and the rule that draws each part (`src/web.rs::nav_with`, at
`ab99a22`):

| Part | Drawn when | Template |
|---|---|---|
| `gonk` (the brand, links `/`) | always | `gonk.xsl:112` |
| Ledger menu (`<details>`, "Ledgers" or "Ledger: {name}") | the caller reads a ledger; one ledger is its name and no menu | `view:ledger-menu`, `src/web.rs::ledger_menu` |
| Dashboard | the caller reads a ledger | `view:dashboard-link` |
| Decisions | the caller may decide something (`close`/`write` on a ledger, or the Queue), or is on `/decision` | `view:decision-link` |
| Browse, Harness | the caller reads a repository (root) | `view:browse`, `view:harness-link` |
| Queue, with a live count (10 s poll) | the caller reads a root and holds `urn:cap:annotate` (`queue::offers_queue`) | `view:queue` |
| Layers, with a live count (10 s poll) | the caller holds the Layers read scope | `view:layers-link` |
| Feeds | the Layers rule | `view:feeds-link` |
| Inquiries | the server mounts the inquiry client and the caller holds its read token | `view:inquiry-link` |
| Views | the caller reads the views declaration | `view:views-link` |
| Onboard | the server onboards nodes and the caller reads the page | `view:onboard-link` |
| SPARQL | **always** (no gate) | `gonk.xsl:124` |
| Toolbox | the server serves one (`gonk.toolbox.dist`) | `view:toolbox-link` |
| "Some sections are hidden…" | `withholds()`: a ledger, Browse or the Queue was left out for want of a grant | `view:withheld` |
| "Signed in as {label} (grant {grants})", "Reopen writes with passkey", "Sign out on all devices", "Sign in with passkey", "Passkeys need localhost" | drawn hidden; `web/gonk.js` shows the right ones after `GET /auth/session` | `#auth` |
| Theme chooser (ikigai-ui: "Theme", a `<select>`, "Apply") | always | `<!--theme-chooser-->` |
| Add-ons row, under the header | the server has a `gonk.face` | `view:face-link` |

Measured, signed in as an owner with every link and one add-on, header plus add-on row:

| Width | Today |
|---|---|
| 320 px | 339 px (header 309) |
| 768 px | 170 px (header 141) |
| 1280 px | 138 px (header 109) |

At 768 and 1280 the row wraps after a different link at each width, so where Toolbox or Feeds
sits depends on the window. At 320 the links run over five lines with nothing to say which belong
together, and the signed-in text and its 40 px button come after all of them.

**Found while reading, and fixed by the proposal:** Browse, Harness, Queue, Layers, Onboard,
SPARQL and Toolbox never carry `aria-current`, even on their own page. Only Dashboard, Decisions,
Feeds, Inquiries and Views do. The one-ledger link ("Ledger: default") is 22 px tall, under the
24 px target size (measured, section 11).

## 2. Placement (question 1)

The header becomes **two parts in one `<header class="top">`**:

1. **The identity line: where and who.** The brand and the ledger menu on the left; the
   signed-in block and the theme chooser on the right.
2. **The page line: one `<nav aria-label="Pages">`** holding three groups in a fixed order,
   **Work**, **Outside**, **Tools**, each a word followed by its links. The "Some sections are
   hidden" sentence ends the line.

The Add-ons row stays its own row under the header.

| Part | Goes | Why |
|---|---|---|
| Ledger menu | Identity line, right after the brand | It is not a page: it says which ledger you are in and changes it. It is the control people use most, it is already a menu, and it stays where it is today. |
| Dashboard, Decisions, Browse, Harness, Queue | **Work** | gonk's own pages (Brian's group). |
| Layers, Feeds, Inquiries | **Outside** | What comes from other servers and other people (Brian's group). |
| SPARQL, Toolbox | **Tools** | Brian's group. |
| **Views** | **Tools** | The Views page is where the views declaration is read and edited (`src/views_page.rs`): it configures how gonk arranges ledgers. It shows no work of its own. Alternative: inside the ledger menu, beside "All ledgers". That costs a second click and hides it from anyone who never opens the menu. |
| **Onboard** | **Tools** | It administers this server: it lists nodes asking to join and gives the command that approves them. It is visited rarely and only by an operator. Alternative: off the header altogether, reached from the Dashboard's System tab. That passes the rule better (section 7, step 1), but it needs a link on the Dashboard first. Left to Brian (D3). |
| Theme chooser | Identity line, last | It is a setting for this browser, not a page, so it goes with the person, not with the pages. A person who needs high contrast must find it at once, so it stays at the top, not in a footer. Moving it to the footer would save one line on a phone (36 px measured at 320, nothing at 1280; D7) and costs exactly that person. |
| Add-ons row | Its own row under the header, unchanged | Those pages are the deployment's, not gonk's, and gonk does not vouch for them. The row says "Add-ons" in words and is quieter than gonk's links on purpose (ledger #3279), and a face page shows the same row in its slim bar (`src/face_frame.rs`). Folding it into Outside would erase the line between "not gonk's but gonk shows it" (Layers) and "the deployment's own code" (a face). |
| "Some sections are hidden…" | End of the page line | It is about links that are missing, so it goes where they would be. Today it sits in the signed-in block, far from the links it explains. |
| Sign-in states | Identity line (section 5) | They are about who you are. |
| First-passkey paragraph | Under the header, unchanged | It is a whole sentence with a command in it, not a header part. |

## 3. Form (question 2)

Three forms were compared. A and B were drawn and measured; C was only reasoned about.

- **A. Labeled groups, always visible.** Each group is a word ("Work") and a list of links. Nothing
  opens or closes.
- **B. One menu per group.** "Work ▾", "Outside ▾", "Tools ▾", each a `<details>` drawn like the
  ledger menu.
- **C. Hybrid.** A at wide widths and B at narrow ones, using one `<details>` per group whose
  content CSS shows at wide widths (`::details-content`).

| | A. Labeled groups | B. One menu per group | C. Hybrid |
|---|---|---|---|
| Clicks to a page | 1 for every page | 2 for every page (open, choose) | 1 wide, 2 narrow |
| Seen without opening anything | Every link and both counts | The three group words, plus each count, which must then move into its group's summary ("Work · Queue 12") | Wide: everything. Narrow: as B |
| Keyboard | Tab reaches each link: 19 stops for an owner, the same as today (measured, section 11). The signed-in block's 3 stops now come before the links (the identity line comes first in reading order) | 4 stops for the closed summaries. Reaching a page is Tab to its group, Enter, then Tab through the list. With a script, Escape and a click outside should close it, as the ledger menu does: new script | Two behaviors to learn, depending on the window |
| Screen reader | One navigation landmark, "Pages", holding three lists named "Work", "Outside" and "Tools", so the list name says which group a link is in (section 11) | Three disclosure buttons, each "collapsed" or "expanded", and a list inside each; a count has to be read as part of the button's name | A summary that says "collapsed" while its links are shown, unless it is hidden at wide widths; untested in any screen reader, and the riskiest |
| Phone (320 px), owner | 349 px with the add-on row (today 339). Every link stays one tap away | 336 px: only 13 px less, because the signed-in block and the theme chooser take most of the height in both forms | As B |
| 1280 px, owner | 122 px with the add-on row (today 138): two planned lines | 99 px: one line | As A |
| 200% text at 320 px, no sideways scroll | Pass (measured, section 11) | Pass | Not drawn |
| Scripts off | Nothing to open | `<details>` opens with no script | Depends on `::details-content` support. A browser without it shows B |
| New script | None | A close-on-Escape/outside-click handler, if it should match the ledger menu | As B, plus a test per browser engine |

**Recommendation: A.** It is the only form where both counts are always seen and every page is
one click away, and it needs no script and no new widget. B saves 23 px at 1280 and 13 px at 320.
That is not worth hiding the Queue's count behind a word or doubling the clicks to every page.
C is the right answer only if the header must be one line wide and every link one click away;
it rests on a CSS feature gonk has never relied on and a pattern no screen reader has been tried
with. Revisit it if the page line itself ever needs a third line at 1280.

**What A does not do: make the phone header shorter.** At 320 px it is 10 px taller than today
for an owner, and 35 px taller for a reader with few grants (281 against 246), because each
group's word costs a little width. On a phone the gain is order, not height. What takes the
height there is the identity part (the ledger button, the name, the sign-out button and the theme
chooser are about 150 px of the 349), and B does not change that either.

## 4. Counts (question 3)

- **Always seen.** In A no group ever closes, so the Queue's and Layers' counts are on screen on
  every page at every width, inside their links as today. At 320 px a link wraps as a whole (the
  word and its count are one inline-flex box), so a count never sits on a line apart from its
  link.
- **A slot drawn before the first poll.** Today a badge is `:empty { display: none }`, so the
  first answer widens the link and pushes every link after it sideways. The proposal draws a
  fixed slot (`.count-slot`, `min-inline-size: 2.4em`, tabular figures). **Measured:** with the
  slot empty and with counts of 0, 9, 99 and 999, the link after it starts at the same x
  (123.1 px), so nothing moves. At 9,999 it moves 4.1 px and at 99,999 11.4 px, once, when the
  count first reaches that width. A Queue above 999 is itself the alarm. The cost of the slot:
  about 2 em of blank space after "Layers" when nothing is new.
- **Focus never moves.** Each poll replaces the badge inside the link (`innerHTML` for the Queue,
  `outerHTML` of the badge for Layers), never the link itself, so a focused link stays focused.
  This is today's behavior and stays.
- **In words.** The Queue's whole sentence is still the link's description (`#queue-state`), and
  Layers still says ", 3 new" to a screen reader. Color is never the message.
- **In form B** a closed group would have to name the count's owner in its summary ("Work ·
  Queue 12", "Outside · 3 new"), or the number would sit beside a word it does not belong to. The
  mock-up shows the cost: two of the three summaries grow by a pill.
- **No new poll and no new request.** The two badges keep their one poll each. The slot is
  markup.

## 5. The signed-in block (question 4)

**Short form:** **`{label} · grant {grant}`**, with the label in the text color and weight 600,
and the grant muted. The "·" is a CSS mark with empty alternative text, so a screen reader hears
"Signed in as laptop, grant owner": "Signed in as" and the comma are kept in a visually hidden
span. The element's text still begins "Signed in as", which `web/gonk.js:1922` reads when an
invite ends a session.

| Case | Shown |
|---|---|
| One grant | **laptop** · grant owner |
| Several grants | **laptop** · grants owner, release-signer, reviewer (plural from the session's `grants` array, which `/auth/session` already answers) |
| A long label | Wraps inside the block, which is at most 36 characters wide; `overflow-wrap: anywhere` breaks a label with no spaces. Never cut short, never an ellipsis, never only in a tooltip. Mock-up "long" |
| Signed in, no proof key in this browser | The name, then **Reopen writes with passkey**, then **Sign out on all devices** |
| Signed out | **Sign in with passkey** only. "Some sections are hidden until you sign in." is at the end of the page line |
| Signed in, grant withholds something | "Some sections are hidden: your grant does not include them." at the end of the page line |
| No passkey support, or the wrong host | "This browser has no passkey support" / "Passkeys need localhost" in the place of the sign-in button, as today |

**What is lost, by wording:**

- "Signed in as" is no longer visible. It is still read, and the name in bold beside "Sign out
  on all devices" says the same to a sighted reader. A person who has never seen gonk loses the
  words that say what the name is. The alternative is to keep "Signed in as" visible and drop
  only the parentheses ("Signed in as **laptop** · grant owner"), which costs 85 px (measured)
  (D4).
- "(grant owner)" becomes "· grant owner": no meaning is lost.
- **"Sign out on all devices" is kept word for word.** "Sign out" alone would save 94 px (measured)
  but would lose the fact that it ends every session of this person, on every device
  (`POST /auth/logout-all`). Someone expecting it to end only this browser's session would be
  surprised on their phone (D5).
- **Its button gets smaller, not its words:** 24 px tall at 0.9 rem instead of the 40 px default
  button. That is where most of the space goes today.
- **Scripts off:** as today, a signed-in session's name is not shown, because `web/gonk.js` draws
  it from `/auth/session`. Drawing it in the page on the server would show it with scripts off,
  at no new request, but the page's HTML would then vary by session label as well as by grant (D9).

**The label is the passkey's label**, as today. `/auth/session` also answers `person.label` when
the passkey names a person (ledger #4745). Showing the person's name instead would match how
their comments are signed, but it would lose which passkey (which device) is signed in (D8).

## 6. Fewer links (question 5)

- **A group with no link is not drawn:** no word, no empty list. For an owner all three groups
  are drawn. For a signed-out reader of one ledger, Work has Dashboard and Tools has SPARQL, and
  there is no Outside at all.
- **A group with one link keeps its word:** "Tools SPARQL", "Work Dashboard". The word is what
  makes the place stable: SPARQL is under Tools for everyone, so a person who gains a grant finds
  the new link in the group they already know.
- **"Some sections are hidden…"** still appears exactly when `withholds()` says so, now at the end
  of the page line. Its words do not change. It still never says which section.
- **Every link is still drawn only for a caller who can use it.** The gates in section 1 do not
  change. A group is drawn from whatever `nav_with` emits, so a gate stays in one place.

Mock-ups "few" (a reader with one grant: Work has Dashboard, Browse and Harness, and Tools has
SPARQL) and "out" (signed out: Dashboard and SPARQL) show both cases.

## 7. The rule for the next link (question 6)

**The test, in this order:**

1. **Does a person open it on purpose, from anywhere?** If it is reached from one page (an item, a
   ledger, a finding, a layer), or only as one step of something, link it from that page and not
   from the header.
2. **Is it the deployment's?** Then it goes in the **Add-ons** row, never a group.
3. **Whose is what it shows?**
   - **Work:** what this gonk holds and decides: its ledgers, its repositories, its reviews.
   - **Outside:** what comes from other servers or other people.
   - **Tools:** what acts on gonk itself rather than showing work: queries, conversions,
     configuration, administration.
4. **Is its group full?** A group holds at most **six** links. A seventh page joins an existing
   page (a tab, a section) or replaces a link; it does not make the group longer.
5. **Its gate** is written beside it in `nav_with`, and if a grant can hide it, `withholds()` counts
   it.

In one line, for the code comment: *"Header link? Only if people open it on purpose from
anywhere. Its group is whose it is: gonk's work, someone else's, or a tool acting on gonk. At most
six per group."*

Applied to today's pages: every current link passes step 1 except Onboard, which is borderline
(D3). Decisions joins Work (5 of 6). Nothing today needs step 4.

## 8. Every bar (question 7)

| Bar | Today | After |
|---|---|---|
| `web/gonk.xsl` `header.top` | Built from `nav_with`'s view elements | Built from `nav_with`'s `view:nav-group` elements (build item 1) |
| `src/workspace_page.rs` `HEADER` | A constant: "Home", "Dashboard", "Queue", **shown to every caller**. That breaks the rule that a link appears only for a caller who can use it: a caller who may not decide sees Queue | Drawn from the same groups as gonk's header, from `nav_for(web, capability)`, inside ikigai-ui's shell (build item 3) |
| `src/face_frame.rs` slim bar | "gonk", the face's name, "add-on", the Add-ons list | **Stays slim, on purpose.** A face page belongs to the deployment and has its own `banner`, and the slim bar marks the line between gonk and that page. It keeps the brand link to `/` and the Add-ons list, and gains no groups. It shares the Add-ons definition (one roster: `face::listed`), as it does today |

**One definition afterward:** the list of header links, each with its group, its label, its
path and its gate, held in one table in `src/web.rs` that `nav_with` walks. The XSL draws whatever
groups arrive, and the workspace bar renders the same output. A new page is one row in that table.

**ikigai-ui: not now.** The proposal uses only ikigai-ui's tokens (`--fg`, `--muted`, `--rule`,
`--surface`, `--accent`, `--bg`, `--radius`) and its theme chooser. A "navigation group" part (a
word and a list of links) could join ikigai-ui's `base.css` and its shell header once a second
host wants it. Moving it before there is a second user would fix a shape that gonk is still
changing. Build item 4 is that move, drafted for later; nothing is filed.

## 9. Mock-ups

Rendered as described in "How this was read". The ledger names (`default`, `garden`, `kiln`),
passkey labels (`laptop`, `phone`), grants (`owner`, `reader`, `release-signer`, `reviewer`) and
the add-on (`intake`) are invented. Each image is the header, the add-on row when there is one,
and the top of the page. "Height" is the header plus the add-on row.

### Built header, item 1

The before images immediately below use invented names. The corresponding item 1 owner-header
fixtures after the change are [320 px](header-bar/built-owner-light-320.png),
[768 px](header-bar/built-owner-light-768.png), and [1280 px](header-bar/built-owner-light-1280.png).
The browser fixture answers the existing session request with the invented label `laptop` and grant `owner`; its server does not mount Onboard or Toolbox.

### Today, signed in as an owner, for comparison

| | Light | Dark | Height |
|---|---|---|---|
| 320 px | ![Today's header at 320 px, light: gonk, the Ledgers button and Dashboard on one line, then Decisions, Browse, Harness, Queue 12, Layers 3, Feeds, Inquiries, Views, Onboard, SPARQL and Toolbox over four more lines, then "Signed in as laptop (grant owner)", a large "Sign out on all devices" button, the theme chooser and the Add-ons row.](header-bar/today-owner-light-320.png) | ![The same, dark.](header-bar/today-owner-dark-320.png) | 339 px |
| 768 px | ![Today's header at 768 px, light: the brand, Ledgers and six links on the first line, six more on the second, the signed-in text, sign-out button and theme chooser on the third.](header-bar/today-owner-light-768.png) | ![The same, dark.](header-bar/today-owner-dark-768.png) | 170 px |
| 1280 px | ![Today's header at 1280 px, light: every link and the signed-in text on the first line, the sign-out button and theme chooser wrapped onto a second line.](header-bar/today-owner-light-1280.png) | ![The same, dark.](header-bar/today-owner-dark-1280.png) | 138 px |

### Proposed (A), signed in as an owner with every link

| | Light | Dark | Height |
|---|---|---|---|
| 320 px | ![Proposed header at 320 px, light: gonk and the Ledgers button; "laptop · grant owner"; a small "Sign out on all devices" button; the theme chooser; then three ruled-off groups: "Work Dashboard Decisions Browse Harness Queue 12", "Outside Layers 3 Feeds Inquiries", "Tools Views Onboard SPARQL Toolbox", each wrapping under its word; then the Add-ons row.](header-bar/owner-light-320.png) | ![The same, dark.](header-bar/owner-dark-320.png) | 349 px |
| 768 px | ![Proposed header at 768 px, light: gonk and Ledgers on the left with "laptop · grant owner" and the sign-out button on the right; the theme chooser below; then "Work Dashboard Decisions Browse Harness Queue 12" on one line and "Outside Layers 3 Feeds Inquiries   Tools Views Onboard SPARQL Toolbox" on the next.](header-bar/owner-light-768.png) | ![The same, dark.](header-bar/owner-dark-768.png) | 184 px |
| 1280 px | ![Proposed header at 1280 px, light: the identity line (gonk, Ledgers, then on the right "laptop · grant owner", the sign-out button and the theme chooser) and below a rule the page line: "Work Dashboard (current, bold and underlined) Decisions Browse Harness Queue 12", "Outside Layers 3 Feeds Inquiries", "Tools Views Onboard SPARQL Toolbox".](header-bar/owner-light-1280.png) | ![The same, dark.](header-bar/owner-dark-1280.png) | 122 px |

### Proposed (A), signed in with few grants (a reader: one root, no Queue, no Layers)

| | Light | Dark | Height |
|---|---|---|---|
| 320 px | ![Proposed header at 320 px for a reader: "phone · grant reader", the sign-out button, the theme chooser, "Work Dashboard Browse Harness", "Tools SPARQL", and "Some sections are hidden: your grant does not include them."](header-bar/few-light-320.png) | ![The same, dark.](header-bar/few-dark-320.png) | 281 px (today 246) |
| 768 px | ![The same at 768 px, light.](header-bar/few-light-768.png) | ![The same, dark.](header-bar/few-dark-768.png) | 147 px |
| 1280 px | ![The same at 1280 px, light: the identity line and one page line, "Work Dashboard Browse Harness   Tools SPARQL   Some sections are hidden: your grant does not include them."](header-bar/few-light-1280.png) | ![The same, dark.](header-bar/few-dark-1280.png) | 88 px |

### Proposed (A), signed out

| | Light | Dark | Height |
|---|---|---|---|
| 320 px | ![Proposed header at 320 px signed out: "gonk Ledger: default", the "Sign in with passkey" button, the theme chooser, "Work Dashboard", "Tools SPARQL", "Some sections are hidden until you sign in."](header-bar/out-light-320.png) | ![The same, dark.](header-bar/out-dark-320.png) | 218 px (today 216) |
| 768 px | ![The same at 768 px, light: two lines.](header-bar/out-light-768.png) | ![The same, dark.](header-bar/out-dark-768.png) | 78 px |
| 1280 px | ![The same at 1280 px, light: "gonk Ledger: default" with "Sign in with passkey" and the theme chooser on the right; below, "Work Dashboard   Tools SPARQL   Some sections are hidden until you sign in."](header-bar/out-light-1280.png) | ![The same, dark.](header-bar/out-dark-1280.png) | 78 px |

### A long label, three grants, and "Reopen writes with passkey"

| | Light | Dark | Height |
|---|---|---|---|
| 320 px | ![Proposed header at 320 px for "work laptop with the long passkey label · grants owner, release-signer, reviewer", wrapped over three lines, then "Reopen writes with passkey" and "Sign out on all devices" buttons, then the groups.](header-bar/long-light-320.png) | ![The same, dark.](header-bar/long-dark-320.png) | 425 px |
| 1280 px | ![The same at 1280 px: the name and grants wrap over two lines on the right of the identity line.](header-bar/long-light-1280.png) | ![The same, dark.](header-bar/long-dark-1280.png) | 147 px |

### Form B, for comparison (light only)

| | Light | Height |
|---|---|---|
| 320 px | ![Form B at 320 px: gonk and Ledgers; Work 12, Outside 3 new and Tools as three menu buttons; then the signed-in block and theme chooser.](header-bar/menus-light-320.png) | 336 px |
| 1280 px | ![Form B at 1280 px: one line, gonk, Ledgers, Work 12, Outside 3 new, Tools, then the signed-in block and theme chooser.](header-bar/menus-light-1280.png) | 99 px |

### The proposal's stylesheet

The mock-ups add these rules over `gonk.css`, using only existing tokens. The build would fold
them into `gonk.css` and replace the `.top` rules they override. About 2.7 kB raw, against
5.7 kB of room under the `css` budget in `tests/page-budgets.toml`.

```css
.top.bar { gap: 0.35rem 1rem; padding: 0.4rem 1rem 0.3rem; }
.bar-where { display: flex; flex-wrap: wrap; align-items: center; gap: 0.5rem 1rem; }
.ledger-only a { display: inline-flex; align-items: center; min-height: 24px; } /* 22 px today */
.bar .auth { margin-left: auto; gap: 0.25rem 0.75rem; }
.bar .ui-theme { margin: 0; }
.bar .ui-theme label { font-size: 0.9rem; color: var(--muted); }
.who { margin: 0; overflow-wrap: anywhere; max-inline-size: 36ch; }
.who-name { color: var(--fg); font-weight: 600; }
.who-grant::before { content: "\00B7\00A0" / ""; color: var(--muted); margin-inline-start: 0.35rem; }
.bar .auth button { min-height: 24px; padding: 0.15rem 0.6rem; font-size: 0.9rem; }
.bar-pages {
  flex: 1 1 100%; display: flex; flex-wrap: wrap; align-items: center; gap: 0.15rem 2rem;
  border-top: 1px solid var(--rule); padding-top: 0.3rem;
}
.nav-group { display: flex; flex-wrap: wrap; align-items: center; gap: 0 0.5rem; }
.nav-group-label { color: var(--muted); font-size: 0.85rem; }
.nav-group-list { display: flex; flex-wrap: wrap; gap: 0 0.85rem; list-style: none; margin: 0; padding: 0; }
.bar-pages .navlink { min-height: 24px; gap: 0; }
.bar-pages .navlink[aria-current="page"] {
  color: var(--fg); font-weight: 700; text-decoration: underline;
  text-decoration-thickness: 2px; text-underline-offset: 0.3em;
}
.bar-pages .withheld { margin: 0; }
.count-slot { display: inline-block; min-inline-size: 2.4em; margin-inline-start: 0.3rem; font-variant-numeric: tabular-nums; }
@media (max-width: 40rem) {
  .bar .auth { margin-left: 0; flex: 1 1 100%; }
  .bar-pages { display: block; }
  .nav-group { display: block; padding: 0.1rem 0; }
  .nav-group + .nav-group { border-top: 1px solid var(--rule); }
  .nav-group-label { display: inline-block; min-inline-size: 4rem; }
  .nav-group-list, .nav-group-list > li { display: inline; }
  .nav-group-list > li { margin-inline-end: 0.7rem; }
  .nav-group-list .navlink { overflow-wrap: anywhere; }
}
```

The markup of one group (`nav_with` would emit `view:nav-group name="work"`, and the XSL draws):

```html
<nav class="bar-pages" aria-label="Pages">
  <div class="nav-group" data-group="work">
    <span class="nav-group-label" id="nav-group-work">Work</span>
    <ul class="nav-group-list" aria-labelledby="nav-group-work">
      <li><a class="navlink" href="/dashboard" aria-current="page">Dashboard</a></li>
      …
    </ul>
  </div>
  …
  <p class="note withheld" data-withheld-notice="true">…</p>
</nav>
```

Code names follow the naming rule: singular, type first, every partition by a named key
(`view:nav-group` with `name="work|outside|tool"`, `.nav-group[data-group]`, `#nav-group-{name}`).
The words a person reads are "Work", "Outside" and "Tools" (D2).

## 10. Decisions for Brian

| # | Decision | Recommendation | What the alternative costs |
|---|---|---|---|
| D1 | The form | **A: labeled groups, always visible** | B (menus): two clicks to every page, counts moved into summaries, a new close-on-Escape script, and 23 px saved at 1280. C (hybrid): two behaviors, a CSS feature gonk has never relied on, and no screen-reader evidence |
| D2 | The group words | **Work, Outside, Tools** | "gonk" for the first group repeats the brand beside it. "Elsewhere" or "Network" for the second are vaguer about whose it is. "Others" reads as "miscellaneous" |
| D3 | Views and Onboard | **Both in Tools** | Views in the ledger menu: a second click, and hidden from anyone who never opens the menu. Onboard off the header: fits the rule better, but first needs a link from the Dashboard's System tab |
| D4 | Signed-in text | **"{label} · grant {grant}", "Signed in as" read but not shown** | Keep "Signed in as" visible: 85 px wider (measured) |
| D5 | Sign-out wording | **Keep "Sign out on all devices"; make the button smaller** | "Sign out": 94 px saved (measured), and the words no longer say it ends every session |
| D6 | "Some sections are hidden" | **End of the page line** | Leave it in the signed-in block: far from the links it explains |
| D7 | Theme chooser | **Identity line, last** | Footer: 36 px saved at 320 (measured) and none at 1280, and the control is hard to find for the person who needs it |
| D8 | Whose name | **The passkey's label, as today** | The person's label (`/auth/session` `person.label`): matches how comments are signed, but loses which device is signed in |
| D9 | Name and grants with scripts off | **Later, its own item** | Drawn by the server now: visible with scripts off, but a page's HTML then varies by session label as well as by grant |
| D10 | One definition | **One table in `src/web.rs`; the workspace bar uses it; the face bar stays slim** | Leave the workspace bar's constant: it keeps showing Queue to callers who may not decide |
| D11 | ikigai-ui | **Not now; move the group part up when a second host wants it** | Now: fixes a shape gonk is still changing, and needs an ikigai-ui release before gonk can build |
| D12 | A new stable hook | **Add `.nav-group[data-group]` to `page_assets::STABLE_HOOKS`** | Leave it out: a deployment that wants to hide or restyle one group has nothing stable to aim at |

## 11. Accessibility

The proposal follows [ACCESSIBILITY.md](../../ACCESSIBILITY.md) and adds no new widget: one
navigation landmark with three named lists of links, and the controls that exist today.

### Checked on the mock-ups

| Check | Result | Evidence |
|---|---|---|
| No sideways scroll at 320 px, 100% text, scripts on and off | Pass | Every variant: `scrollWidth` = `clientWidth` = 320 (the program in the pull request, Chrome 156) |
| No sideways scroll at 320 px, 200% text (`html { font-size: 200% }`), scripts on and off | Pass | Every variant, including today's. The first draft failed here (403 px, a fixed 4.25 rem label column), and the column was replaced by wrapping |
| Targets at least 24 × 24 px | Pass for the proposal | Every link, button, summary and select in the header and add-on row, at 320 and 1280, in all four proposed variants. Today's one-ledger link is 22 px tall; the proposal fixes it (`.ledger-only a`) |
| axe-core 4.13 on the header | Pass | 0 violations: owner, few, signed out, long and Form B, light and dark, 320 and 1280 (20 runs) |
| A live count never moves the links beside it | Pass for 0–999 | The next link's x is the same (123.1 px) with the slot empty and at 0, 9, 99 and 999. At 9,999 it moves 4.1 px once |
| State in words, not color | Pass (by design) | The current page is weight 700, a 2 px underline and `aria-current="page"`. Groups are named in words. Counts are numbers |
| Scripts off | Pass (by design) | Nothing opens or closes in A. The ledger menu stays a `<details>` |
| High contrast theme | Blocked | Not rendered. Only tokens the contrast test (`tests/shared_ui_2834.rs`) already holds are used, `--muted` for the group words included |
| Screen reader | Blocked | None was run. The transcript below is Chromium's accessibility tree read through Playwright, not a screen reader |

### Keyboard walk (measured: Tab from the top of the page, owner, 1280 px)

1. Skip to content
2. gonk
3. Ledgers (opens the ledger menu with Enter or Space)
4. Sign out on all devices
5. Theme (select)
6. Apply
7. Dashboard (current page)
8. Decisions
9. Browse
10. Harness
11. Queue (12, described by its sentence)
12. Layers, 3 new
13. Feeds
14. Inquiries
15. Views
16. Onboard
17. SPARQL
18. Toolbox
19. intake (Add-ons)

The same 19 stops as today, in a different order: today the three signed-in and theme stops come
after Toolbox. At 320 px the order is identical, and the focus moves down the page line by line (from the
top line to 322 px), never back to an earlier line. Signed out, at both widths: Skip to content, gonk,
default, Sign in with passkey, Theme, Apply, Dashboard, SPARQL.

### Screen reader transcript (expected, from the accessibility tree, owner)

```text
link "Skip to content"
banner
  link "gonk"
  navigation "Ledgers": button "Ledgers", collapsed
  "Signed in as laptop, grant owner"
  button "Sign out on all devices"
  combobox "Theme": Auto (system)
  button "Apply"
  navigation "Pages"
    "Work"  list "Work", 5 items
      link "Dashboard", current page
      link "Decisions"
      link "Browse"
      link "Harness"
      link "Queue 12", description "12 findings wait for a decision; a pass is running."
    "Outside"  list "Outside", 3 items
      link "Layers, 3 new"
      link "Feeds"
      link "Inquiries"
    "Tools"  list "Tools", 4 items
      link "Views"
      link "Onboard"
      link "SPARQL"
      link "Toolbox"
navigation "Add-ons"
  "Add-ons"  list, 1 item: link "intake"
main
  heading level 1 "Dashboard"
```

Signed out, the page line reads: navigation "Pages", "Work", list "Work" 1 item, link
"Dashboard", "Tools", list "Tools" 1 item, link "SPARQL", "Some sections are hidden until you sign
in." The group word is said twice (as text and as the list's name). A build may hide the visible
word from the tree (`aria-hidden`) and keep the list's name, if a screen reader run shows the
repetition gets in the way.

## Upgrade from older versions

- **Nothing persisted changes.** No file under the data home, no config key, no grant. No page's
  URL changes. A downgrade restores the flat row.
- **Stable deployment hooks (`page_assets::STABLE_HOOKS`, README "What a deployment may rely on"):**
  `header.top` stays, and still wraps the whole bar. `#main` and `#status` do not move. No stable
  hook is removed or renamed. D12 would add `.nav-group[data-group]`.
- **Unstable markup that changes** (a deployment stylesheet or script that relies on it should
  be checked): the header's links move from direct children of `header.top` into
  `nav.bar-pages .nav-group-list li`, so a rule such as `header.top > a.navlink` stops matching.
  `.navlink` itself stays. `.auth` moves from the end of the flat row to the identity line.
  **`#auth-who`** becomes a `<p>` holding `.who-name` and `.who-grant`, and its visible text
  changes from "Signed in as laptop (grant owner)" to "laptop · grant owner". Its `textContent`
  still begins "Signed in as". The "Some sections are hidden" sentence (`[data-withheld-notice]`)
  moves out of `#auth` and into the page line.
- **Tests that pin today's text** and would change with build item 2:
  `tests/browser/add_grant_3388.mjs`, `public_origin_4700.mjs`, `signed_out_session_4443.mjs`,
  `enrol_signed_in_3384.mjs` (the "Signed in as … (grant …)" string).

## 12. Draft build items, in order

One repository each. Nothing is filed: these are drafts for the dispatcher.

| # | Repository | Item | Acceptance test |
|---|---|---|---|
| 1 | ikigai-gonk | **The header in groups.** One table of header links in `src/web.rs` (key, group, label, path, gate), walked by `nav_with`, which emits `view:nav-group name="work\|outside\|tool"` in that order, each holding its links. `gonk.xsl` draws the identity line and `nav.bar-pages`. The "hidden sections" sentence moves to the end of the page line. `aria-current` goes on every header link whose page is shown. A `.count-slot` around both badges. The rules of section 9 go into `gonk.css`. The section 7 rule is written as the table's doc comment | Rust (`tests/header_groups_5282.rs`): for an owner, a reader with one root and no `annotate`, and an anonymous caller, the header's groups and links are exactly section 6's, in order; a group with no link emits nothing; `withheld` appears exactly when `withholds()` is true; every page in the table is in exactly one group, and no group has more than six. Browser (`tests/browser/header_groups_5282.mjs`): at 320, 768 and 1280, in every theme, at 100% and 200% text, scripts on and off, no sideways scroll; Tab order equals DOM order; every target is at least 24 × 24; after the Queue badge's first answer, the next link's x is unchanged; `aria-current` on each page's own link. `tests/page-budgets.toml` still holds. CI axe passes on `examples/axe_site.rs` |
| 2 | ikigai-gonk | **The short signed-in block.** `web/gonk.js` draws `.who-name` and `.who-grant` from `/auth/session` (`grant` or `grants` from the `grants` array), with "Signed in as" in a visually hidden span; a smaller sign-out button with the same words | Browser: one grant reads "laptop · grant owner" on screen and "Signed in as laptop, grant owner" as text content; three grants say "grants"; a 60-character label wraps with no sideways scroll at 320 px; the reassert button appears without a proof key. The four tests in "Upgrade" are updated to the new text |
| 3 | ikigai-gonk | **The workspace bar from the same table.** `workspace_page.rs` replaces `HEADER` with the groups from `nav_for(web, capability)` | Rust: a workspace page for a caller who may not decide has no Queue link; for an owner it has the same groups and links, in the same order, as `/dashboard`. Browser: the workspace page at 320 px has no sideways scroll |
| 4 | ikigai-ui (later, only when a second host asks) | **A navigation-group part:** a word and a list of links, in `base.css` and the shell header, with gallery examples | ikigai-ui's gallery and axe checks pass for the part in every palette; its contrast test holds `--muted` group words on `--surface`; gonk then drops its own rules and its build item 1 tests still pass |

## Rejected

- **A "More" menu for whatever does not fit.** It hides a different set of links at each width,
  which is today's wrapping problem again, and it has no rule.
- **Icons in place of words.** State and place must be said in words, and an icon needs a word
  beside it anyway.
- **A side navigation drawer on phones.** It needs script to work well, it hides both counts, and
  a phone gains little height from it (section 3: the identity part is most of the height).
- **Hiding the name and grants behind an account menu.** Brian asked for them to stay visible.
