# Changelog

## Unreleased

- **Ended sign-in sessions are removed every 5 minutes, even on a quiet server (ledger
  #4569).** Before, an ended passkey session was refused at once, but its record stayed in
  memory and in `gonk/sessions.json` until someone presented it again, anybody signed in, or
  the server restarted. Now a timer removes ended sessions every 5 minutes. It writes the same
  sign-out log line as before, and rewrites the file only when it removed something.

- **The server states how long sign-in sessions and QUIC connections last (ledger #4569).**
  A new module, `src/practices.rs`, builds these statements from the server's configuration:
  how long a passkey session is kept (unused, and from its sign-in) and may write, and when
  the QUIC door closes a connection. Each statement has a
  check (Pass, Fail or Blocked) with its evidence. The README's new section "What this server
  keeps, and for how long" says the same in plain words. It also covers the ledger and its
  backups, which are not stated in the module until the shared vocabulary has a term for "kept
  with no time limit". Nothing is served yet.

- **The Dashboard links to open items whose close condition needs a person (ledger #4831).**
  On the Ledgers tab, follow “2 items cannot be closed as things stand” to the items and
  their reasons in Doctor. Each item's status now links to what is missing. The count
  updates with the chart and disappears at zero. Each chart reads only its own ledger;
  a failed count is retried after a write or one minute. Missing items link to readable
  ledgers, while unreadable items are identified by IRI. The item page shows the ledger's
  reason when a condition cannot be checked. No stored data changes or migration.

- **One person can no longer fill the server's sessions (ledger #5357).** The session limit
  is now per person, over all of that person's passkeys: 8 by default
  (`gonk.http.sessions.per_person`). Before, the limit was 16 per passkey. A new sign-in past
  the limit ends that person's least recently used session, and the page says "You are signed
  in on 8 devices. The oldest was signed out." The server's limit is now a setting,
  `gonk.http.sessions.max` (1 to 16384), and rises from 256 to 1024. That default comes from the measured
  cost of one session: 547 bytes in memory, measured with a counting allocator, and 449 bytes
  in `gonk/sessions.json`, which is rewritten whole on every change. When the server is full,
  a sign-in first drops ended sessions, then sessions nobody has used for 15 minutes. It never
  ends a session used more recently than that. A page in a background tab sends no requests,
  so its session can be ended this way. If too few sessions are idle, the sign-in is refused
  and no session ends. The refusal names the full limit and says how many minutes until enough
  sessions can have gone. "Reopen writes" and "Add grant" replace your own session, so a full
  server lets them through. All three actions say how many of your sessions were signed out,
  for example "You are signed in on 8 devices. The 5 oldest were signed out." What ends a
  session by age is unchanged.

  ### Upgrade from older versions

  A `gonk/sessions.json` written by an earlier release loads unchanged. A person who already
  holds more than 8 sessions keeps every one of them until their next sign-in. That sign-in
  ends their least recently used sessions down to 8, counting the new one, and the page says
  so. Other people's sessions are not touched. To keep the old server limit, set
  `gonk.http.sessions.max = 256`.

- **With JavaScript off, the ledger explains why filing is unavailable (ledger #5377).**
  The ledger and item pages hide forms that need a script to sign changes. You can still
  search the ledger and read items.

- **Browse keeps the selected line and keyboard focus during live updates (ledger #5376).**
  Selecting a line as a file opens no longer reloads the file. An unchanged file stays in
  place. When the file changes, Browse highlights the selected line again, restores focus
  and waits for unsent text to be sent or cleared.

- **A page's save or close is refused when the item changed since the page was opened (ledger
  #5488).** Every form that replaces something sends what the page showed: the item page's
  Save (title, body and priority), Close and Reopen send the item's `if_digest`, Close also its
  `if_claim_digest`, and a listing row's Close sends both. The digests are the item's as the
  page drew it. Adding a comment, a label or a link, claiming and deferring replace nothing and
  are not guarded. When the ledger refuses because the item changed, nothing is written and
  nothing typed is lost: the item page comes back as the item is now, says in one sentence what
  changed and who did it ("lawnboy-claude claimed this 4 minutes ago. Nothing was closed."),
  keeps the text, priority or close reason that was sent, and moves focus to that sentence,
  which is an alert. Going ahead is one deliberate step: the refused form carries the new
  digests, and its button says what it will do ("Close anyway and end lawnboy-claude's claim",
  "Save over the newer text", "Reopen anyway"). A second change before that step is refused
  again. A listing row's refused Close comes back as the listing with the same sentence, naming
  the item, as an alert that takes the focus, and the row's button says what going ahead will do.
  Text typed in the edit box keeps the digest it was typed over when another form redraws the
  page. A save sent twice says the text is
  already saved. There is no way to send these forms unguarded. Release claim, Delete and Purge
  are not guarded.
  - **Upgrade from older versions:** nothing stored changes. A page drawn by an older gonk has no
    digest in its forms, and its write is accepted unguarded, as before, in this release only:
    the release after this one refuses an edit, close or reopen sent through `/act` without
    `if_digest`. Reload any page left open across the upgrade.
- **Invites end with the person's last passkey, and can be listed and canceled.** Revoking a
  person's last passkey also cancels every outstanding `passkey invite --person` link for that
  person; the answer says how many and how to make a new one. While the person has another
  passkey nothing is canceled, and the answer names what is outstanding. New:
  `ikigai-gonk passkey invite --list` (a short id, the expiry, and the person or grant; never
  the code, which is not stored) and `ikigai-gonk passkey invite --cancel <id>`. Each
  cancellation is a `gonk:PasskeyInviteCanceled` line in `gonk/passkeys.log`.
- **One sentence for an invite that is not good.** An invite that was never issued, was used,
  was canceled or has expired is refused in the same words at every step, before the browser
  makes a passkey and before a label or a grant is looked at.
- **A label names one person and holds no control character.** A new passkey is refused a
  label another person has, even when no passkey has it now, and one with a control character
  or a bidirectional control; the invite stays good. The commands print such a character in an
  older label spelled out (`\u{1b}`).
  - **Upgrade from older versions:** nothing to do. An older `invites.json` is read as it is.
    An invite an older gonk made for a person has no note of whether that person had a passkey
    then, so it is held to its expiry and to cancellation only. An older label is never
    refused: it loads, signs in and is kept. To bring back someone whose last passkey was
    revoked, use `passkey invite --person`: a person's label stays that person's.
    Going back to an older release works: it ignores the new `had_passkey` field in
    `invites.json` and the new line in `passkeys.log`.
- **ikigai-ledger 0.28.6 and ikigai-layers 0.14.3, with ikigai-rdf 0.7.2.** An item's comments
  can be read a page at a time (`urn:iki:ledger:{ledger}:comment` answers a read with `item`,
  `limit`, `before` and `max-bytes`), and one item can be read without them (`comments=none`), so
  a client is not stopped by an item with megabytes of comments (ledger #5496). A close can say
  "only if nobody has claimed it since I looked" (`if_claim_digest=`, ledger #5487). The holder of
  an item can leave a checkpoint for the next one, shown on the item's page (ledger #5456). The
  list of ledgers is faster after a write (ledger #5467). JSON-LD whose context terms lead to one
  another more than 64 deep is refused before it is parsed (ledger #5511).
  - **Upgrade from older versions:** nothing to do. Nothing stored is rewritten.

- **Security: every spelling of a sign-out works when the server cannot read its passkeys
  file (ledger #5500).** The fix for ledger #5426 recognized a sign-out by the path's exact
  text and by `POST` alone, so it covered `POST /auth/logout` and `/auth/logout-all` (with or
  without a slash at the end) and nothing else that reaches the same sign-out: the passkey
  resource's own address `/iki/gonk/passkey/logout`, `PUT` (which the server treats as a write
  as it does `POST`), doubled slashes (`//auth/logout`, `/iki//gonk/passkey/logout`) and
  colons (`/iki/gonk/passkey:logout`, `/iki:gonk:passkey:logout`). When `gonk/clients.json`
  could not be read, a sign-out by any of those answered that it had worked and cleared the
  cookie, but ended nothing, and the same cookie worked again once the file was readable. Now
  the server decides by the resource the request reaches, not by how its path is spelled: every
  one of them does what `/auth/logout` does. It ends every session of the passkey the cookie
  belongs to and adds `"otherPasskeysUnchecked": true` to the answer in that case only; if no
  session can be ended, the sign-out is refused and the cookie is kept for a retry. Signing out
  everywhere (`logout-all`) still ends sessions only through `/auth/`;
  `/iki/gonk/passkey/logout-all` and `//auth/logout-all` name no session, so they are refused
  and end nothing, as when the file is readable. The cookie gives no other route any authority
  in that state.
  - **Upgrade from older versions:** nothing to do; nothing stored, no route and no grant changes.
- **ikigai-layers 0.14.2 (ledger #5495).** A layer host on 0.14.2 makes an entry readable
  before it announces it. An older host can announce it a moment too early, and the Layers page
  then never lists or counts that message. The fix is in the HOST, which gonk's tests run and
  gonk itself does not: a gonk that reads an older host can still miss a message until that
  host is updated.
  - **Upgrade from older versions:** nothing to do; nothing stored changes.

- **The Layers page says which inquiry page has the new messages (ledger #5499).** The
  Inquiries row said only "1 new", so a new message in Spam was looked for under Waiting
  inquiries. Now each link says its own count, inside the link so a screen reader says it with
  the name: "Waiting inquiries, 2 new" (inquiry and holding together, as that page shows both)
  and "Spam, 1 new". A link with nothing new has no count, and one whose layer is not read yet
  says "not read yet". When every new message is spam, the row's heading says "1 new, in spam".
  The header's count and the tab's mark are unchanged. Opening the Spam page clears only the
  Spam link's count. The row still shows numbers and fixed words only, never a message.
  - **Upgrade from older versions:** nothing to do; nothing stored, no route and no grant changes.

- **Security: signing out works when the server cannot read its passkeys file (ledger #5426).**
  When `gonk/clients.json` could not be read, Sign out answered that it had worked and cleared
  the cookie, but ended nothing. The session stayed open, and the same cookie worked again once
  the file was readable. On a shared machine, the next person could use it. Now a sign-out in that
  state ends every session of the passkey the cookie belongs to. `/auth/logout` and
  `/auth/logout-all` add `"otherPasskeysUnchecked": true` to their answer in that case only: the
  person's other passkeys could not be listed, so they may still be signed in. The page says so
  in one sentence after the reload. If no session can be ended at all, the sign-out is refused
  and the cookie is kept for a retry. The cookie gives no other route any authority in that
  state.
  - **Upgrade from older versions:** nothing to do; nothing stored, no route and no grant changes.

- **Which reads got slower after an upgrade? (ledger #5470)** An operator can ask
  `Source urn:iki:gonk:upgrade:timing` for text or JSON. It lists the slowest reads first,
  shows how often each ran and how long it took before and now, and says when more reads
  may need to be computed again. It also counts the reads it cannot judge.
  - **Upgrade from older versions:** nothing to do. Older logs do not name the version.
    With the file log on, gonk can compare after the next upgrade.

- **One row per inquiry (ledger #5311).** Moves to ikigai-inquiry 0.5.1. When an action was
  interrupted, an inquiry could leave a second copy behind and show twice. Each page now shows it
  once, and an action clears every copy you saw. If two people act on one inquiry at the same
  moment, no message is lost.
  - **Upgrade from older versions:** nothing to do; nothing stored, no route and no grant changes.

- **Security: the identity folder is private whichever command makes it (ledger #5472).** Run as
  the first command in an empty config home, `client add NAME --cert FILE` made `gonk/` with the
  mode the umask gives, usually 755. The files in it were already private (600), but anyone with an
  account on the machine could list their names. Starting gonk before it had a client did the
  same. Starting gonk, and every command that enrolls, unenrolls, rotates or mints a client, now
  makes the folder 700 first and narrows one that is wider.
  - **Upgrade from older versions:** nothing to do. The next start narrows a `gonk/` folder left at
    755.

- **Security: a private script keeps its description to itself, and one ledger's writes no longer
  show in another (ledger #1552).** Moves to ikigai-script 0.7.4 and ikigai-ledger 0.28.5.
  - Anyone who could reach the door and knew the name of a published query or plan could ask what
    it takes, and the answer repeated its opening comment, its parameters' notes and defaults, and
    the graphs it reads. That is now said only for a script published `public=true`. For a private
    one the answer keeps the parameters' names and types and the grant to run it. Whoever may read
    the script finds the rest at `urn:script:{name}`. That a name is published can still be learned
    by asking for it.
  - A ledger's doctor, and the JSON of its stalled list and of an item's waiting line, say when they
    were checked. A write to any ledger on the server moved that time, so someone granted one ledger
    could see that another was written. Now only their own ledger's writes move it.
  - **Upgrade from older versions:** nothing to do; nothing stored changes, and scripts already
    published follow the new rule. An assistant choosing among private scripts sees less about each:
    publish a script `public=true`, or let the assistant read it, to give it the description. A plan
    that runs another script must now be published by someone who may read or run that script.

- **Layers: a layer host back at an earlier position is followed again without a restart
  (ledger #5406).** When a layer host came back at an earlier feed position (restored from a
  backup, or a layer cleared), gonk kept the old, higher position, so every long poll was
  refused and retried at once: about 1,500 polls a second, and nothing new was counted until
  gonk restarted.
  - gonk now takes the host's position, reads that layer again from the start of its window in
    place of the old copy, and says so once in its log, naming the layer and the old and new
    positions.
  - What a person had seen on that layer counts as new again: their unread cursor on it goes
    back to 0, because positions on the old numbering say nothing about the new one. Some
    messages they had already seen may be counted again, but no waiting message is missed.
  - A refused long poll is never retried at once. It waits like a lost connection: 1 second,
    doubling while the refusals go on, at most 60. The layers are read again before the wait, so
    the counts are right during it.
  - **Upgrade from older versions:** nothing to do. The cursor file keeps its format, and a file
    written by an older gonk still reads. A host that went back while gonk was stopped, or that
    had already passed the old position again when gonk reached it, is not detected: as before,
    the person's cursor is held at the host's position.

- **The web door no longer tells anyone whether a named person has a passkey (ledger
  #5398).** `POST /auth/register-options` checked a label before its invite, and so did `POST
  /auth/register`: with no invite or a made-up one, a taken label answered "another passkey is
  already labeled" and a free one answered a challenge or "this invite is not valid", so anyone
  who could reach the door could test a name. Now both check the invite first.
  `register-options` looks at a label only with a valid invite: a label alone gets the same
  challenge as `{}`. `register` refuses an invite it does not know before anything else, so a
  taken and a free label get the same refusal. With a valid invite, a taken label is still
  refused before the authenticator is asked (ledger #3384), and the invite is still good. ⚠ So
  a person holding a valid invite can still learn that a label is taken; the invite limits who
  can ask, not what they learn. `login`, `login-options`, `add-grant-options` and `add-grant`
  take no name: `add-grant-options` needs a session first, and the other two refusals that
  differ need a credential id, which only the authenticator holding it and that person's own
  session ever see.
  - **Upgrade from older versions:** nothing to do for the page; it already sends its invite
    with its label. A script that called `register-options` with `{"label": …}` and no invite to
    ask whether a label is free now always gets a challenge: send the invite too. A `register`
    with an unknown invite and an already-enrolled credential id now answers "this invite is not
    valid" rather than "this credential is already enrolled".

- **Tenant isolation suite (ledger #1552).** Two tenants share one host, each with a `write`
  grant on its own ledger, and the tests ask what B can read, change or tell of A's.
  `tests/tenant_isolation_1552.rs` asks the kernel; `tests/tenant_doors_1552.rs` asks a real
  gonk through its HTTP and QUIC doors, and checks who can open its local socket. Each sweep
  takes its names from the running host: the door's route table and the caller's own action
  list. Nearly every check has a control that shows A the same thing.
  `docs/tenant-isolation.md` says what is covered, what has no control and what is not checked.
  Five leaks were found, and all five are fixed: a stored script run (ikigai-script 0.7.3),
  passkey names (ledger #5398), item ids that counted every ledger's writes (ledger #5399,
  ikigai-ledger 0.28.4), a private script's description (ikigai-script 0.7.4), and the time a
  ledger was last checked (ikigai-ledger 0.28.5). Each is now a check that must pass.
  - **Upgrade from older versions:** nothing to do. Tests, a document and one hidden helper
    (`doors::route_patterns()`).

- **A brand-new person accepts an invite at the public address (ledger #5369).** A new browser
  test, `tests/browser/public_invite_5369.mjs`, starts a real gonk with
  `gonk.http.public_origin` and `gonk.http.public_bind` behind a small TLS proxy. It makes its
  own certificate and key and commits neither. It invites a new name to one ledger and drives
  Chromium's virtual passkey through the printed public link: create the passkey, read, comment,
  sign out, sign in again. The second ledger is refused and not listed. A spent, never-issued or
  expired link is refused in words that name no one. Two wording changes come with it. An
  expired invite now says "ask the person who sent it to you for a new one" instead of naming
  `ikigai-gonk passkey invite`, a command its reader cannot run. The page no longer starts a
  passkey refusal with "invalid argument `content`:". The README's public-origin section now
  covers a brand-new person as well as a second device.

- **Layers: one Inquiries row that counts only messages waiting for you (ledger #5401).** For a
  reader of the inquiry views, the five layers the inquiry client names are one row,
  "Inquiries", linking to Waiting inquiries, Spam and Confirmed spam, saying in words how many
  messages wait in each of inquiries, holding and spam and how many are new. A message is new
  when it is pending, arrived after the viewer last opened the page that shows it (the
  waiting page marks inquiries and holding seen, the spam page spam), and the page's own
  identity did not put it there: Confirm as spam, Not spam, Remove and Mark handled no longer
  raise the count. A viewer without the read token sees none of the five, and they add nothing
  to the count. Examples and intents are not listed; their pages still answer, the examples
  page linking to Confirmed spam and the intents page saying nothing there is to be done. On
  every other layer an event stamped with the page's own identity is no longer new; the
  follower keeps the newest 1000 feed events per layer (position and principal) to tell,
  reading a feed page by page to its end, and counts older ones, and any position a read did
  not answer, as new. A layer's own page leaves your own posts out of its New marks, its
  "older" sentence and its live announcement. The row reads each layer's pending messages to
  their end, up to 10,000 (past that it says "or more"). `LayersView::poll` reads the door
  once without waiting. `inquiry::bind` takes the Layers pages' `Views`.
  - **Upgrade:** nothing to do. `layers-view/cursors.json` keeps its format: an older gonk
    reads it after a downgrade, and no layer becomes unread (counts only fall).

- **`/decision` reads hand-backs with the ledger's filter (ledger #5270).** The hand-back part
  is `items awaiting=dispatcher status=open`, every page of it, in place of `next
  excluded=all` and a SELECT of `ledger:awaitingAt`: "waiting since" is the row's
  `awaiting_at`, and every row's "blocks {n} open items" is the row's `blocking` count. A
  claimed item that is also blocked now counts toward its blocker (`next` gave it one reason,
  "claimed"). The page no longer ranks each whole ledger, so a `blocks` cycle no longer keeps a
  ledger's hand-backs off it. `decision::Handbacks` is now `decision::Labeled` (the rows of one
  listing): code that built its `next` and `awaiting_at` fields builds rows that carry
  `awaiting`, `awaiting_at` and `blocking` instead. No ledger version change: this needs the
  ikigai-ledger 0.28.2 this server already requires.

- **Page preferences (ledger #5333).** Native page contracts now list `theme`, `safe` and
  `comments` so kernels that check argument names can accept existing links. Framed face
  files declare `safe`. The inquiry action declares `before` and `after`, its private
  embedding source declares `model` and `text`, and SPARQL POST declares the fallback
  `query`. Rendering and defaults are unchanged.

- **Security: a script run's result is shown only to a caller who holds what the run held (ledger
  #1552).** Moves to ikigai-script 0.7.3. A run record (`urn:script:{name}:run:{id}`) showed its
  result, its error and its grants to anyone who may read or run the script, so a person or client
  granted a script and not the ledger it reads could read that ledger's items there. They now see
  that the run happened, who ran it, when, and whether it succeeded; the rest is withheld, and
  says so. If you granted someone a script without its ledger, install this version. Upgrading
  needs no step: nothing stored changes, and runs recorded by older versions follow the rule too.
  A teammate who should read a run's result needs the ledgers it read (`--ledger <name>=read`).

- **Time to resume after an answer, and ids that count one ledger (ledger #5360, #5399,
  #5366).** Moves to ikigai-ledger 0.28.4.
  - A worker whose lease ran out while waiting for a person gets one full claim period from the
    last answer to resume. During that time, `next` keeps the item claimed and the Stalled claims
    panel leaves it out. Older gonk versions marked the lease expired and listed the item as
    stalled as soon as the answer arrived.
  - The ids of one ledger's items, comments and events no longer show how many writes other
    ledgers on the same server made between them.
  - Sessions are listed in the order they happened. Two that started within one second could be
    listed the wrong way round.
  - **Upgrade from older versions:** nothing to do. Ids already written stay valid.

- **Questions reach a person (ledger #5265).** Moves to ikigai-ledger 0.28.2. A question a
  claim's holder asks (`comment asks=true`) is the first row under "Needs a person" on
  `/decision`, one row per waiting question, saying who asks, since when and what, and linking
  to the item; only a reader who may close or write in its ledger gets the row, and only such a
  ledger is read for questions (every page of `items awaiting=person`). The item's page says each
  question's state in words, naming who answered by their label and the page's time format, and,
  to a reader who may answer, offers one form per waiting question that sends `note answers=`.
  The item's page now updates live from `/l/{ledger}/rev`, but redraws, and says "This item was
  updated.", only when its card's `data-digest` (what the card shows, without the ledger's token)
  differs: a write to another item says nothing. While text is typed and not sent it holds the
  redraw and says "This item changed. The new version shows when you send or clear what you
  typed."; while focus alone holds it, "… when you leave the form." An untouched page is never
  held: the Queue's hold (`midDecision`) now compares a text box with what the server drew, not
  with "", so the edit form's full body box holds nothing. Sending one form keeps every other
  form's text, and an open "Edit title, body and priority" stays open. The dispatcher view (`urn:iki:gonk:dispatch:{ledger}`) lists each waiting
  question as an `asked` attention record, once per reader's acknowledged cursor, across restarts.
  gonk does not know who dispatched an item, so these two are where a question is told.
  - **Upgrade:** a host at ikigai-ledger 0.28.1 or older has no questions; this version needs
    0.28.2. ⚠ Upgrade every host that serves the ledger: a host at 0.28.1 or older still serving
    it reports the item in `next` as handed back (it then shows under "Waiting for review" too),
    clears the question on any dispatcher comment (the page then says "ended"), and leaves the
    wait behind on a release. A question asked under an older host has no `asked` feed entry; it
    still gets its row and form here, since both are read from the item, not the feed.

- **A short signed-in block (ledger #5298).** The header shows the passkey's label and its grant
  as **laptop** · grant owner (or "grants owner, reviewer" when the session holds several),
  where it said "Signed in as laptop (grant owner)". "Signed in as" and the comma are still
  read by screen readers, and the element's text still begins "Signed in as"; the "·" is a CSS
  mark with empty alternative text. A long label wraps inside a block at most 36 characters
  wide. "Sign out on all devices" keeps its words on a 24 px button at 0.9 rem. With scripts off
  nothing changes. Design: `docs/design/header-bar.md` section 5.
  - **Upgrade:** a deployment stylesheet or script that read `#auth-who`'s text as "Signed in as
    {label} (grant {grant})" now finds "Signed in as {label}, grant {grant}" (or "grants a, b"),
    with the label in `.who-name` and the grant in `.who-grant`.

- **Confirmed spam is readable, with undo (ledger #5306).** gonk moves to ikigai-inquiry 0.5.0
  and serves its confirmed view at `/inquiry/view/name/confirmed`: what a person confirmed as
  spam, newest first, 50 to a page, each with Not spam (`confirmed-not-spam`: back to the
  inquiries, trained as ham, its example withdrawn), Remove (`confirmed-remove`: the kept message
  leaves spam, the example stays) and Block sender. The spam and confirmed views link to each
  other, the inquiry tabs gain "Confirmed spam", the page updates live from `/rev/inquiry` like
  the spam page, and the spam page lists every day with spam waiting. Same read token as the
  other views; `confirmed-not-spam` needs triage and curate, `confirmed-remove` triage.
  - **Upgrade:** grant the identity named by `gonk.layers.view` `read` on the examples layer
    (`urn:cap:layer:read:inquiry-example-{owner}`) beside `say`. Without it Confirm as spam, Spam
    on a held inquiry and the confirmed page answer 403 naming that grant, and nothing moves.
    Confirm as spam now keeps the sender's name and reply address in the spam layer until a
    person removes them; the layer host keeps a receipt of what Remove takes until the layer's
    `retain` expires it. Deploy ikigai-inquiry 0.5.0's `layers/` files (the withdrawal shape) to
    the layer host.

- **Grouped header (ledger #5297).** Pages are grouped under Work, Outside and Tools,
  with current-page marks and reserved count slots.
  - **Upgrade:** page links are no longer direct children of `header.top`. Check deployment
    stylesheets for selectors such as `header.top > a.navlink` and use `header.top .navlink` instead.

- **Read inquiries from Layers (ledger #5295).** Readers of the owner's Inquiries page can
  follow links from the overview, kind tabs and individual layers to pending or spam
  inquiries. The examples and intents pages explain what they hold. Messages, names and
  reply addresses stay on Inquiries.
  - **Upgrade:** no configuration, grant or stored data changes.

- **The header links the decision page (ledger #5283).** "Decisions" stands beside Dashboard for a
  reader who may decide something: close or write on a ledger they may read, or the review Queue.
  A reader who can decide nothing is offered no link. It has no count, so it adds no poll.
  `/decisions` now redirects to `/decision` (`308`, query kept); it answered 404.
  - **Upgrade:** nothing persisted changes.

- **The decision page shows the review Queue and updates itself (ledger #5269).** If you may
  decide findings, `/decision` has one row for the review Queue under "Waiting for review":
  "Decide {n} findings in the review Queue", ranked as priority 0 while a finding of the most
  serious severity is pending, 1 for the next, 2 otherwise. While the Queue has not counted yet,
  its part says "still counting" and the page never says "Nothing waits". If you may not decide
  findings, the page shows no trace of the Queue. The page now updates itself: it asks
  `/rev/decision` every 15 s (no store read) and swaps in `/decision/rows` when something changed,
  but only when you are at the top with focus outside the list. When you have scrolled down, the
  change is held and announced, and nothing you are reading moves. A write that changes nothing
  the page lists (a lease renewal, a comment on an unlisted item) is not announced, and a change
  that lands before the page's first poll is still shown. The Queue's row ranks by its oldest
  pending finding ("oldest found Dec 20"). A repository slower than half a second no longer
  hides the rest: the row is drawn from the repositories that are ready and the part says how
  many are still being counted; one that cannot be read becomes "could not be read" and is not
  read again for a minute. One counted once whose later read fails keeps its last count, and
  the part says that count is old ("could not be read again, so their last count is shown"),
  never "Nothing waits"; it is read again after a minute or once it changes. A held change is
  announced once per hold, however many writes follow. Opened from a link on another site, the page says it cannot tell what
  waits for you and offers "Check again", never "Nothing waits".
  - **Upgrade:** nothing persisted changes. The JSON face gains a Queue part and row for readers
    who may decide findings (`kind: "queue"`, `outcome: "counting"`, `since_is:
    "oldest-finding"`, `undated_findings`) and `opened_from_another_site` at the top; a client
    that read only ledger rows should skip a row without `ledger`. Downgrading removes `/decision/rows` and
    `/rev/decision` (404) and loses nothing.

- **A page of what waits for your decision: `/decision` (ledger #5268).** It lists, across every
  ledger you may read, the open items labeled `needs-person` (under "Needs a person") and then the
  hand-backs awaiting their dispatcher (under "Waiting for review"), each only where you hold
  close or write on its ledger, most urgent first, each with a line saying why. Every labeled item
  is read, past the 500 one answer holds. A ledger not read in full is named with what was
  missed and why (a refused read, your time budget, an answer too large, an unavailable store, a
  `blocks` cycle, items that could not be listed), and then the page never says "Nothing waits".
  A ledger you may not read is never named or counted. Signed out, and with no ledger to read,
  the page says so. The same content is JSON at `/decision?as=application/json` and
  `urn:iki:gonk:decision`. New optional config key `gonk.decision.label` (default
  `needs-person`).
  - **Upgrade:** nothing persisted changes and the page writes nothing. If you set
    `gonk.decision.label`, remove that line before going back to an older gonk, which refuses an
    unknown config key.

- Browsers can now keep gonk's shared scripts and styles between page loads (ledger #5273).
  They check for changes on each load and download a file again only when it changes.

- **A drafted SPARQL query's preview is its own answer (ikigai-nl 0.8.1, ledger #5238).** The check
  behind "ask in plain words" ran a slightly different query for some drafts: a FILTER inside a
  nested group, and arithmetic in parentheses such as `10 - (?v - 1)`. It now runs the draft as
  written, or reports an error and runs nothing. ikigai-script moves to 0.7.2 with it.
  - **Upgrade:** nothing persisted changes. If you published a script after checking such a draft,
    check it again: the answer may differ from the preview you saw.

- CI now checks response sizes, first-load requests and server work for the ledger list,
  a large item, the review Queue, the Dashboard and their unchanged polls (ledger #5258).
  See [Page budgets](README.md#page-budgets) to run the check or review a limit.

- **Stored update scripts could delete more than they should; fixed (ikigai-script 0.7.1, ledger #5237).** A stored SPARQL script could run a different query than its author wrote. Three shapes were affected: a FILTER inside a nested group, arithmetic in parentheses such as `10 - (?v - 1)`, and `WITH <g>` together with a `GRAPH <g> { … }` block. Read scripts with these shapes gave wrong answers.
  - **Upgrade:** nothing persisted changes and no script has to be published again; the fix applies the next time a script runs. If you have update scripts of these kinds, check their run records and the graphs they write. A corrected script may answer differently from what you have been seeing. A script that cannot be reproduced exactly is now refused before anything runs, and the message names it.

- Rehearse the restore of each scheduled backup, opt-in (ledger #4837). With `gonk.backup.rehearse = "every"` (or `"every 7"`, or `"once per 7d"`; off by default), the scheduled job restores the archive it has just written into a fresh private directory under the backup directory (the gzip decompressed directly, then the restore's own staging, load and verification), checks the counts against the sidecar, records the result and removes the directory. Both formats, and the scripts archive with its own restore. The record is a `rehearsal` object in the sidecar (a chunked snapshot's is `rehearsal.json` beside its manifest): result (`passed`, `failed` or `not run`), the class of failure, when, how long, and a sentence naming the archive, what failed and what to do. The cadence is kept in `.rehearsal-state.json` in the backup directory, so pruning does not shorten it; after a failed or not-run rehearsal the next scheduled backup is rehearsed whatever the cadence says. `urn:iki:gonk:backup:status` says it for the newest archive, for each archive in the rotation, and for a failure no rehearsal has passed since. The System tab's backup lines gain a Rehearsal row, and a failed rehearsal needs attention until a later one passes; that tab and `urn:iki:gonk:system:store` carry the result, times and kind of failure, never the sentence (which can name graphs and paths). A rehearsal runs only in the scheduled job, in the timer's thread, so the next backup waits for it; it waits for a backup that outlives the job's deadline; a panic in it is a recorded failure and the schedule goes on; one without the disk it needs is recorded as not run and does not fail the backup; a directory left by a crash is removed at the next start. The key set with no backup scheduled stops the start. A chunked snapshot's restore now names the piece it refuses.
  - **Upgrade:** nothing to do. Sidecars written by every older release read as "never rehearsed". Turning the key on rehearses only the backups taken from then on. A config without the key behaves as before. `.rehearsal-state.json` is new: a host without it (every host on its first rehearsal) rehearses the next scheduled backup, whatever the cadence. An older gonk ignores the new sidecar key, `rehearsal.json` and the state file, and refuses a config with `gonk.backup.rehearse` ("unknown config key(s)"), so remove the key before a downgrade. Turning the key off (removing it or setting it to `"off"`) drops the standing failure kept in the state file, whose archive may be pruned: it asks for no attention and the status says it as history. It does not drop the newest archive's own failed record, which keeps "Needs attention" on the System tab (saying that rehearsal is off and no later backup will be checked) until a newer backup replaces it. The state file is kept, so turning the key back on rehearses the next scheduled backup.
- Deleting an item from the command line works again (ikigai-ledger 0.28.1, ledger #5212). The release `ledger-v0.28.0` refused every `delete urn:iki:ledger:item:{id}` sent by the `ikigai` command line, with a sentence about an undeclared argument `content`, because the command line sends that argument empty. An empty one is accepted now. A delete that carries text, or any other argument it does not declare, is still refused.
  - **Upgrade:** nothing persisted changes. If you run `ledger-v0.28.0`, replace the binary and restart; a delete it refused changed nothing, so send it again.

- Guarded writes: moved to ikigai-ledger 0.28.0 (ledger #5187). Editing, closing, reopening or deleting an item takes `if_digest=`, on every door. Read `item.digest` from the item's JSON face (or `ledger:digest` from its Turtle), send it back with the write, and a change someone else made in between is refused as a Conflict (409 over HTTP) with nothing written. Item edits also take `epoch=`. An edit, a deletion and a reopen now answer in JSON with `as=application/json`, as a close already did.
  - **Upgrade: check your scripts first.** Those four writes now refuse an argument they do not declare; it used to be ignored. gonk's own pages and doors send none. Before you send `if_digest=`, check that the write's `Meta` lists it. An older gonk ignores it over HTTP and writes unguarded, and `ikigai -c 'sink … if_digest=…'` against an older gonk replaces the item's text with that word (ledger #5210). Nothing persisted changes, and digests of existing items need no migration.
- `If-Match` and `If-None-Match` work with the view a client read (ikigai-web 0.8.1, ledger #5184, #5186). A JSON ETag now matches a write that selects JSON again (`as=` or `Accept`); it used to be compared with the default view's tag, so a correct `If-Match` was refused with 412.
  - **Upgrade:** nothing persisted changes. Send the same `as=` or `Accept` on the write as on the read the ETag came from.
- Pull requests render again with gh 2.108 and later, and when a file in the diff is binary (ikigai-repo 0.8.1, ikigai-browse 0.25.2; ledger #5207, #5208). gh began refusing a diff that holds terminal escape bytes, which showed in browse as "the diff contains terminal escape sequences". A binary file is now named, with "Binary content, not shown" in place of its bytes, and its content is never sent to a model.
  - **Upgrade:** nothing persisted changes, and annotations on ordinary diffs do not move.

- The agent lane's second half (ledger #5079, `docs/design/working-reserve.md`). Moved to ikigai-store 0.7.3, the pin's true minimum. `gonk.store.agent_lane` in `config.toml` is a whole number of evaluation slots kept for holders of `urn:cap:store:lane:name:agent`; default 0 (no lane). A holder takes a free lane slot and, with the lane full, falls back to the pool. A value above `max_overdue - reserve - 1` stops the start with a sentence naming the key, and startup calls the store's `TimeBudget::validate()` so a bad lane never reaches the store. `gonk.store.caller_share` is checked against the pool the lane leaves (the store clamps a share to the cap less the reserve less the lane), so a share that no longer fits stops the start naming both keys instead of being cut. The Dashboard's System tab shows "Agent lane slots" and how many `grants.json` grants hold the token, a count and never their names, since the System face answers a second operator too (read as the QUIC door reads the file; there is no startup cap on how many, ledger #5075), with a sentence pointing at `gonk.store.agent_lane` and `gonk.store.max_overdue`. The store's slot and lane refusals name the store's Rust setters (`TimeBudget::with_lane`, `TimeBudget::with_max_overdue`, ...); every door now answers them in gonk's keys (`gonk.store.agent_lane`, `gonk.store.max_overdue`, `gonk.store.reserve`, `gonk.store.caller_share`), as do the startup refusals. Version 0.1.6.
  - **Upgrade:** a host with no `gonk.store.agent_lane` line behaves as before. An older gonk refuses a config with the key ("unknown config key(s)"), so remove it before a downgrade. A `grants.json` naming the token is accepted by an older gonk and only loses the priority.

- A ledger's revision token is a counter in memory (ledger #5080, `docs/design/ledger-revision.md`, option A). `/l/{L}/rev` answers `{epoch}.{counter}`, where the epoch is a random 64-bit number chosen at start and the counter is one per ledger in `Web`, so a poll is a map read at any ledger size and poll rate and asks the store nothing (it was 157 ms cold at 5,000 items and 319 ms at 10,000; numbers in the pull request). A root listener on the hub (`Kernel::listen`) moves a ledger's counter when its graph thread is cut and moves every counter on the store-wide `update` and `load` threads. `Kernel::listen` queues are bounded and count the cuts they dropped, so a drop moves every counter ("everything changed"). Every write moves its ledger's token: a comment, a label and a lease renewal too, and a write the store ran and refused moves it (ledger #1105); a request the ledger refuses before writing does not. Session summaries (their own graph) do not. `/rev/ledgers` and `/rev/stalled` keep their shape. `/rev/feed` now carries the same process epoch and a random id chosen when each copy of the layers is made, in place of the heap address of that copy, so a restart, and a `feeds leave` then `feeds join` (a fresh copy whose own epoch counts from 0 again), always read as a change there too. `web/gonk.js` compares the token for equality only.
  - **Upgrade:** nothing persisted changes. Every token differs once after the upgrade (the new epoch), so a page redraws once. A downgrade likewise reads as one change. One writer process is assumed (`DurableStore::open` admits one); a second writer process would make this counter wrong.

- The agent lane's token, `urn:cap:store:lane:name:agent` (ledger #5072, `docs/design/working-reserve.md`, option A), is defined (`budget::AGENT_LANE`), and the HTTP door removes it from every capability it computes, whatever a passkey's grant names, so only clients on the QUIC door or the owner's socket will carry it. It is inert for now. The lane's own slots need an `ikigai-store` release (admission lives in the store, and 0.7.2 has no lane class), so the `gonk.store.agent_lane` key and the dashboard row are not added yet, and every caller is admitted exactly as before. Script and plan runs drop the token (the script ceiling holds the ledgers' reads only). The design note's review leftovers are fixed: the measured ranges say they cover two machines, the slot accounting is machine-independent but the overshoot is not, and the owner's tokens include the log's.
  - **Upgrade:** nothing persisted changes. A grant may name the token. An older gonk after a downgrade reads it as an unknown scope that grants nothing: agents lose a priority they do not have yet, and nothing widens. When `gonk.store.agent_lane` arrives, an older gonk will refuse to start on it as an unknown store key, so remove it before a downgrade.

- The hub can run core's consulted-prefix shadow (ledger #4986). `gonk.kernel.prefix_shadow = true` in the config home's `config.toml` builds the hub with `Kernel::with_prefix_shadow(true)` and prints one startup line; it is off by default, and off builds the hub exactly as before. The shadow is a measurement only and changes no answer. `urn:iki:gonk:kernel:shadow:prefix` reads its counts (live; `urn:cap:gonk:system:read`, like the System tab): every field of core's `PrefixShadowCounts`, shared per kept answer, the mean R, the mean chain length and the time since the hub was built, as labeled text or `as=application/json`. With the switch off it says so. Moved to ikigai-core 0.5.17 (the pin says 0.5.15, where the shadow first ships). README: "Measure the hub's consulted-prefix shadow".
- The Dashboard's **Cache** tab shows core's hit and miss counts ("12 hits. Misses: never 3, expired 0, cut 1, evicted 0, unusable 0."). It used to say "not counted by this kernel". ikigai-core has printed these lines since 0.5.10, so on the new core the tab would otherwise have reported them as lines it could not read. Core's other counter lines (`overlapping misses`, `leaf`, `prefix shadow`) carry no names; they are now recognized and not counted as unreadable.
  - **Upgrade:** nothing persisted changes. The new key is optional.

- The workspace page tells a read-only session in plain words that saving workspaces needs write access (ledger #4769): "Saving workspaces needs write access. Ask the person who invited you to give you write access." The sentence is announced through the page's status region, and the page offers that session no Save control: a person invited only to read, or a writer whose grant became read-only (who still reads what they saved, ledger #4768), sees no Save. A read-only session's workspace saves through `/workspace-sink/…` (and a workspace region it cannot read) are refused (403) in those words, not with the capability sentence naming a `urn:cap:` token. The access log's line for such a refusal still names the scope the person lacked in `needs=` (`urn:cap:ui:workspace:write:person:{person}`). Writers are unchanged and still see Save.
  - **Upgrade:** nothing persisted changes.

- The release binary is signed and notarized (ledger #4983). From this release on, the `ikigai-gonk` binary attached to a `ledger-v*` release is signed with a Developer ID Application certificate under the hardened runtime, with a secure timestamp, and notarized by Apple, so a copy saved by a browser passes Gatekeeper (online, since a bare binary cannot carry a stapled ticket). `codesign -dv --verbose=2 ikigai-gonk` shows the Developer ID authority. The release workflow also takes `publish=false` on a manual run: a dry run that keeps the signed archive as a run artifact and touches no release.
  - **Upgrade:** nothing persisted changes. macOS asks once more for any Keychain item an unsigned or self-built `ikigai-gonk` was allowed to use, because a different signer is a different applicant; allow it again.

- A harness pack names its shape with `harness:rootShape` (ledger #4918). A pack's own shape, and the narrowing shape of a guide, control or incident in it, is now read from `harness:rootShape`, so `harness:appliesTo` keeps its harness-vocabulary meaning: the tool a hook rule applies to. For this release only, the old form still loads: a `harness:appliesTo` whose object is an IRI is read as the shape, and gonk prints one stderr line per pack, once per process, `pack <iri>: harness:appliesTo for a shape is deprecated; use harness:rootShape`. On a subject that carries both, `rootShape` wins and the line says so. A string `appliesTo` (a tool word) is never read as a shape.
  - **Upgrade: rename the property in your packs.** Packs written for older releases load unchanged in this release and print the deprecation line. Replace each shape-valued `harness:appliesTo <shape>` with `harness:rootShape <shape>` before the next release, which drops the old form. Nothing persisted changes. An older gonk does not read `rootShape`, so before downgrading, keep the old form in your packs.

- Moved to ikigai-inquiry 0.4.0 (ledger #4909). The pending view lists the inquiries the holding
  stage has not judged under "Not yet judged", each with **Not spam** (`held-not-spam`: to your
  inquiries, trained as ham) and **Spam** (`held-spam`: to spam marked confirmed, kept as an
  example, trained as spam). A spam row shows its full message in a disclosure, and the spam
  view links to the previous and next day. Those links now name the view's own path
  (`/inquiry/view/name/spam?day=…`), so they also work on the page an action's POST answers
  with. Not spam on a held inquiry needs `urn:cap:inquiry:triage:{owner}` and
  `urn:cap:inquiry:curate:{owner}`, like Not spam; Spam on a held inquiry needs
  `urn:cap:inquiry:curate:{owner}`, like Confirm as spam. An inquiry action or view this gonk
  does not know (the crate's `Action` and `View` are now `#[non_exhaustive]`) is refused for
  every caller, whatever its grant. Spam on a held inquiry saves its example without a vector,
  even with `gonk.inquiry.embed.endpoint` set: only Confirm as spam sends text to Ollama.
  - **Upgrade: add grants.** The identity the `gonk.layers.view` line names (the inquiry
    client's door identity) needs `read` and `take` on the holding layer at the layer host.
    Add `"read", "take"` to its line under the holding layer's mount (`inquiry-hold-{owner}`,
    or the layer `gonk.inquiry.layers` names `holding`) in the collaboration's manifest,
    for example `plasma-gonk = ["read", "take"]`. Each person who presses the two new buttons
    needs the tokens in their passkey's grant in `grants.json`: `urn:cap:inquiry:triage:{owner}`
    and `urn:cap:inquiry:curate:{owner}` for Not spam, and `urn:cap:inquiry:curate:{owner}`
    for Spam. A grant that already holds both for Not spam on spam needs nothing new.
  - **Without them:** without `read` on the holding layer, the whole pending view is an error,
    not a page without the held list: grant it before you upgrade. With `read` and no `take`,
    the held list is shown and both buttons are refused with the host's message naming the
    missing grant (`urn:cap:layer:take:inquiry-hold-{owner}`). The inquiry stays held, but
    ikigai-inquiry 0.4.0 writes the copy before the take is refused. Each refused Not spam
    leaves a copy in your inquiries, and each refused Spam leaves a copy in spam and an example.
    Add `take` before anyone uses the buttons. A passkey without the tokens is refused by gonk
    before anything reaches the host, and the refusal names the missing token.
  - Before downgrading, nothing needs undoing. Earlier gonk releases do not show the held list.
    They leave the new grants unused.

- Gonk keeps its secrets where the config home's `[secret]` section says (ledger #4506, epic ledger #4485). The onboarding controller's key (`ikigai-gonk.onboard.controller`) and each open invite's pairing code (`ikigai-gonk.onboard.invite.*`) go through one ikigai-secret routing backend, built once at start, so a `[[secret.route]]` with `match = "ikigai-gonk.*"` moves all of them to the store it names. The section is read at start and by `onboard init`. A section ikigai-secret refuses stops both with ikigai-secret's own sentence, which lists every problem; nothing in it is half-applied. The start-up summary has a new `secrets` line that says where the secrets are kept; with a section, it also says that `urn:secret:store` and `urn:secret:route` are reserved names. With no section, gonk follows ikigai-secret 0.6.0's host order (`found_install`, `SecretConfig::for_host`, `build_with_keys`), as ikigai-cli does (ledger #4548): a **new install** gets an age-file store in `~/.ikigai/secrets`, each secret encrypted at rest to an X25519 age key file, `secret.key` (in `$CREDENTIALS_DIRECTORY` when systemd passes it, else the config home). Gonk makes that file `0600` on the store's first write and never remakes it; a missing key file stops start, naming the file. While a store is sealed to that one file, start says so on one line, in ikigai-cli PR 779's words: ``the age-file secret store `age-file` has no recovery recipient yet: its secrets are sealed only to the key file …, so losing that file loses those secrets. Keep a copy of it somewhere safe; real identities and a recovery recipient come next (ledger #4495).`` (several such stores are named together in the same one line). An `age-file` store a section names may use `identity = "default"` (the same file, never made for it); any other identity stops start. Requires ikigai-secret 0.6.0.
  - **Upgrade:** an existing install keeps its current store unchanged; only new installs get the age-file store. With no `[secret]` section, an install from before (Keychain items under `ikigai-secret` on a Mac, a file store with secrets in it, or `IKIGAI_SECRETS` set) keeps that store, under the same names, gets no key file, and the summary prints ikigai-secret's notice once as a second `secrets` line. No secret is moved, copied or re-encrypted. Adding a section moves where gonk reads and writes, but copies nothing. **Downgrade:** an older release reads the age ciphertext as raw bytes (it builds a plaintext file store over the same `~/.ikigai/secrets`), so a new install cannot downgrade past this release once it has written a secret; an install from before can.
- Confirm as spam can now embed the example through a local Ollama (ledger #4862). Configure
  `gonk.inquiry.embed.endpoint` and optionally `gonk.inquiry.embed.model` (default `embeddinggemma`).
  Without an endpoint, startup says so once and examples are saved without a vector. If embedding
  fails, the example is still saved without a vector and the failure goes to stderr. Examples
  previously saved without a vector are not re-embedded, and the holding stage skips them.
  - **Upgrade: nothing to do.** Nothing persisted changes, and old config homes behave as before.
    Before downgrading, remove the new keys. Older releases refuse to start with these unknown keys.
- A request the door's capability floor refuses now writes an access line, and its `needs=` column names the scope it lacked (ledger #3830). Before this, such a refusal wrote no line at all, so a grant that still said `urn:cap:exec:git` asking `urn:repo:status` (which needs `urn:cap:exec:read:git` since ikigai-repo 0.6) left no trace in the log. Each door kernel with the access log on installs a tracer that turns the kernel's own denial trace (`DENIED_NOTE`) into the line: `outcome=denied needs=urn:cap:exec:read:git`, for reads and writes alike. The check stays in the door kernel, before dispatch, so `urn:kernel:explain` at a door still names what a request requires, and a refused write still cuts no thread. An endpoint's own refusal, with nothing declared missing, writes no `needs` column. `needs=` names the first scope missing, the one the refusal's sentence names. A request an `ikigai-ipc` client asks to have traced records into the client's collector instead, so its refusal still writes no line.
  - **Upgrade: nothing to do.** Nothing persisted changes: the line gains a column `ikigai-log` already declares, and refusals that wrote nothing before now write a line.
- A workspace as a page in gonk's door (ledger #4577, ikigai-ui workspace proposal 16): `GET /workspace/{+iri}` is ikigai-ui's shell over the workspace atom in the store, composed with `ikigai_ui::Pages` (workspaces and lenses on; family `gonk-workspace`, so none of gonk's own `urn:iki:gonk:page:…` pages changes). The atom is read under the caller's own capability, so a person cannot open another person's workspace. A navigation carries only the session cookie, and a workspace read needs the session's proof of possession (`Gonk-Proof`), so such a navigation gets the shell with a note where the workspace goes, and `web/workspace.js` fetches `GET /workspace-region/resource/{+iri}` signed, as the Dashboard's Cache tab does; it sets the page's title to the workspace's label, does not move focus, and says a failure in the shell's status region. The proof client is one file, `web/proof.js`, which gonk's pages and the workspace page both load (it was a part of `web/gonk.js`). A lensed view is a page at `/lens/name/{lens}/resource/{+iri}` for the lenses served (ikigai-ui's `contact-graph`, `contact-table`, `contact-list` and its default `graph`; any other is 404, named in the path or in a `lens=` argument, which ikigai-ui lets replace a screen's lens, on every workspace route), a resource's view at `/ui/view/resource/{+iri}` is that resource through `graph`, and the shell's artifacts are at `/ui/{tokens.css,shell.js,htmx,scene-renderer.js,base.css}`, each declared as its own media type. `/static/proof.js` and `/static/workspace.js` are new public assets, and since `/lens/` and `/ui/` are gonk paths now, a stored link under them is rewritten as gonk's other paths are. The chooser offers only the served lenses. A save through the page's Sink route whose pane names any other lens is refused in words (the pane, its lens and the lenses served) and writes nothing, by the store's new optional `served-lenses` Sink argument, which the route sets; the store's own name still keeps any lens, since gonk's `gonk-item` and `gonk-dashboard` lenses are saved through it. A workspace already stored with such a pane still opens: that pane says that the lens is not served here, the other panes draw, and the lens is never drawn (before, ikigai-ui's `operations` was drawn in the pane, and a lens nobody binds made the whole page 404). The layer where gonk's item and Dashboard lenses go is marked in `workspace_page::spaces` (proposals 14 and 15 are separate items). A pane whose lens's data the caller may not read says so in words. **Only the routed names are public:** everything the page draws with (gonk's header, ikigai-ui's `Pages` family, the names of ikigai-ui's space in `workspace_page::UI_SERVED` and its example lenses) sits inside an `ikigai_core::Level` behind a mount on `urn:iki:gonk:ui:door:`, so a name inside resolves for an endpoint found inside the level and for no caller, anonymous or signed in, through `/iki/…` or any other path. **Saving from the page waits on ikigai-ui's host fetch hook (ledger #4771):** a save needs the proof too and the shell's own requests carry only the cookie, so until gonk pins that release a save posted from the page is refused with 403 (pinned by a test). The Sink route reads a form's fields from `application/x-www-form-urlencoded` (what the screen posts) and keeps any other body whole as `content`. The store also serves the screen's write Sinks: `…:edit` (`if-version` required; a stale one is a `Conflict` saying "This workspace changed in another window. Showing the latest; your last change was not saved."), `…:revert` (`to-version`) and `…:copy` (`label`, saved as version 1 of a new name in the caller's own partition), each saving through `Versions::save`; each directory a save creates is fsynced as well as its parent, and a copy whose name check cannot be read answers that error.
  - **Upgrade: nothing to do.** New routes and new store names; nothing persisted changes.
- Moved to ikigai-ledger 0.27.6 (from 0.27.2). Every door now serves the ledger's declared close condition (ledger #4825): `item:{id}:condition` (read, declare, remove), its `met` question, the `acknowledgment` Sink and the evidence-kind read; `close reason=done` on an item that declares one refuses, naming what is missing, until it holds. gonk registers no evidence kinds yet, so a requirement that names one cannot be met here; registering them from config, and calling the ledger's startup preflight, is ledger #4845. The move also brings: `next`, `stalled`, `counts`, the doctor and an item's wait queue cacheable again on core 0.5.9 (ledger #4762); less `next` work under CPU contention (ledger #4761); a claim whose cost no longer grows with the ledger (ledger #4819); and inclusive `modified_since`/`created_since` filters on `items` and `count` (ledger #4738).
  - **Upgrade: nothing to do, with two things to know.** Nothing persisted changes shape. ikigai-ledger 0.27.6 reserves the ledger name `acknowledgment`, and gonk does not yet run the preflight that refuses a store holding one, so check that no ledger has that name. A gonk older than this one closes a conditioned item without checking its condition: upgrade every host that writes a ledger before declaring the first condition there.
- The System tab and `urn:iki:gonk:system:headroom` show how close backup, restore and volume measurements are to their limits (ledger #4834). The readout estimates a limit date when at least three retained backups show growth, and successful backups and backup status warn at **act now**. It reads rotation metadata, volume statistics and the existing timer answer, not the dataset. The existing `urn:cap:gonk:system:read` token protects both faces.
  - **Readers:** Backup answers add a `runtime_ms` line; backup status adds act-now sentences and a `headroom_warnings` JSON key. The gonk Book backup transcripts will change at its next pin move. Free-space warnings require the system read token. Stale histories and dates already passed do not produce a forecast date.
  - **Upgrade: nothing to do.** Backup formats, grants and settings do not change. Missing historical fields stay unknown, and scheduled runtime is volatile, available once a new run has completed.
- Onboarding follows a layer host’s entries continuation cursor when an answer reaches its byte budget, so it reads all enrollment requests and entitlements (ledger #4763). Older hosts and hosts without a budget continue to use ordinary page lengths. A cursor that does not advance is refused.
- **A single-file backup past 64 MiB could not be restored (ledger #4832).** Affected: any host whose gzipped backup archive is past 67108864 bytes. The documented restore piped the archive (`source urn:iki:gonk:backup:archive:<name> | sink urn:iki:gonk:restore`), and the archive crosses the socket as one collected answer, which is refused past `ikigai_wire::MAX_FRAME`; the backup took such archives without a word. `urn:iki:gonk:restore` and `urn:iki:gonk:restore:scripts` now take `archive=<name>`, read in process through `urn:iki:gonk:backup:archive:{name}` under the caller's capability (so the by-name form, and only it, needs `urn:cap:gonk:backup` as well as `urn:cap:gonk:restore`; that is not yet declared in the contract, which waits for ikigai-core's per-argument capabilities, and the name is checked exactly as that resource checks it). Both arguments are declared optional, with an exactly-one input group, so `urn:kernel:validate` passes the piped form and the by-name form; both or neither is refused at run time in one sentence. An empty `content` (what a Sink's engine sends when nothing is piped) counts as not given. The backup's answer, its status (text and JSON `pipe`) and `urn:iki:gonk:system:store` (`backup.pipe`) say when an archive is past what the pipe carries, with the by-name command (through "your gonk socket", in words: the backup does not know the socket path). `tests/restore_by_name_4832.rs` restores a backup past the frame by name over a real socket, and pins that the piped form is still refused. `ikigai-wire` 0.7.0 (already in the lock) is a direct dependency. Version 0.1.4.
  - **Upgrade: nothing to do.** Nothing persisted changes; archives from older releases restore by name, and the pipe keeps working for an archive under the frame with any cli. An older gonk has no `archive=`.
- The hub cache is configurable (ledger #4739, from an operator's report). Five keys in the config home's `config.toml` map onto ikigai-core's `CacheConfig`: `gonk.cache.policy` (a name from core's `CACHE_POLICIES`), `gonk.cache.max_entries`, `gonk.cache.max_bytes`, `gonk.cache.protected_percent` (scan-resistant only) and `gonk.cache.partition` (repeatable, one inline table per line, so a host can give large answers a partition of their own). A bad value stops startup and names its line, for example `gonk.cache.policy on line 2: unknown cache policy "unknown"` followed by the names the installed core supports; a zero or unparsable bound and a partition core refuses are refused the same way, never defaulted. The Dashboard's Cache tab shows a Policy row with the policy and bounds in force. The README's "Tune the hub cache" documents the keys. Ledger #4739.
  - **Upgrade: nothing to do.** A config with no `gonk.cache` line gets core's default policy exactly as before, and nothing persisted changes shape. One thing to know: a release older than this one refuses to start on a config that holds these lines (unknown keys), so remove them before a downgrade.
- Posts and feed questions from the Layers page catch up their channel before confirming, so the entry shows at once when the read succeeds. If it fails or times out, the feed delivers it as before (ledger #4818).
  **Upgrade:** Nothing persisted changes; each post now waits for the channel's feed position and its new entries, bounded to 15 seconds.

- A store time budget in a person's grant (`urn:cap:store:budget:<ms>`) now reaches their page reads (ledger #4810, from an operator's report). A page `GET` carries no proof of possession (`Gonk-Proof`), so it kept only the session's reads and the families `identity::UNPROVEN_KEEPS` names, and past a session's write bound only its reads: either way the budget was dropped, every page read ran at the store's 5 s base, and longer ones were refused over-budget. `urn:cap:store:budget:` now sits beside the reads in both places (`identity::UNPROVEN_KEEPS` and `identity::split_past_write`). It changes no state and only lengthens a read the grant already allows, inside the caller's share and the store's ceiling. Three things follow. A session whose grant is reads plus a budget answers `writeSeconds` 0 from sign-in on `/auth/session`. Past the write bound `restore` no longer lists the budget, since the session keeps it. And a grant of reads plus a budget no longer counts as writing somewhere (`doors::writes_somewhere`), so it gets no workspace save, and no read of its own partition either, unless the person saved versions while they could write, when they keep the read (ledger #4768); add one write scope and it gets both. A navigation from another site still drops the budget (`admit::FOREIGN_PAGE_KEEPS`).
  - **Upgrade: nothing to do.** Nothing persisted changes: no grant, session or config shape moves. A session issued by an older release gains the budget at its next request.
- The QUIC door reports an admitted client's grant on its first connection in the process, when its grant name changes, and on its first admission after a refusal, rather than on every connection (ledger #4811). Refusals still name the fingerprint and enrollment command; request access records remain in the log segments.
  - **Upgrade:** nothing persisted changes. A host that parses `gonk.log` for the QUIC grant line will see fewer lines.
- A writer downgraded to read-only keeps reading the workspaces they saved (ledger #4768, decided 2026-12-06). The HTTP door gives a session whose grant cannot write the read of its own workspace partition, `urn:cap:ui:workspace:read:person:{person}`, when that person has saved at least one version (`workspace_store::Versions::has_saved`), and never the save: a save is refused at the Sink's floor, `urn:cap:ui:workspace:write:*`, which stays what it declares, so `urn:kernel:actions` does not offer them a save. A read-only person with nothing saved still holds no workspace grant, and reading never crosses people. Upgraded back to write, the person saves again on top of the versions kept. `doors::HttpDoor` gains a `workspaces` field, the same store `web::Web::workspaces` binds (`None`: no store, and no read is kept). The README says what a downgrade does to saved workspaces.
  - **Upgrade: nothing to do.** No persisted shape changes (`sessions.json`, `grants.json`, `clients.json`, the store). A downgraded person with saved versions gains the read at their next request; no session ends.
- The Layers view reads every entry from a layer host that limits its answers by size (ledger #4758). ikigai-layers 0.14.1 lets a host set `[entries] max_bytes`. When that budget ends an entries answer early, the answer holds only whole entries and names the `after=` to continue from (`layers:continueAfter`). The view stopped at any page shorter than 100 entries. So on such a host a layer page, a filtered feed and the first read of a layer showed only the entries of the first answer, without saying so. Each read now continues from the cursor. It stops when a page has no cursor and is short, when a page is empty, or when a cursor or page does not advance. All three places share one reader. Where the view wants only the newest entries, it asks for them with `last=`: `last=50` for a filtered feed and for a layer it has no feed position for, and `last=1` for a feed's newest entry on `/feed`, which before read from the feed position, or from the start without the feed grant. Moves ikigai-layers to 0.14.1, and the test dev-dependency `age` to 0.13.0 for the post-quantum state key 0.14 requires.
  - **Upgrade: nothing to do; an older layer host still works.** A host older than ikigai-layers 0.14.1 does not know `last=`: 0.13 ignores it and answers from the start, and a host may refuse it as an invalid argument. When an answer to `last=N` holds more than N entries, or `last=` is refused, the view pages that host from the start with `after=` and `limit=` and keeps the newest N, the same entries `last=` answers. It remembers this per host for the life of the process and asks that host with `after=` from then on; for a feed's newest entry on `/feed` it reads such a host from just before the feed position, as before, and from the start only without the feed grant. Nothing persisted in gonk changes.
- A store for workspace atoms that keeps every version (ledger #3960, ikigai-ui workspace proposal 17), as the `ikigai_gonk::workspace_store` module, `grants::workspace_grants` and the new `web::Web::workspaces` field. `urn:iki:ui:workspace:person:{person}:name:{name}` answers the latest atom as `application/json; version=n`, and a Sink with `content` (and an optional `if-version`) saves the next version. `…:version:{n}` answers one version, cacheable because it never changes. `…:as-of:{instant}` answers the version in force at that instant, and `…:versions` lists them all. A save writes a private `0600` temporary, fsyncs it, and hard-links it to `{n}.json`, which never replaces an existing file, then fsyncs the directory, and the first save into a person or a workspace also fsyncs the parent of each directory it created. Two saves of the same version, in one process or in two, answer `Conflict` rather than overwriting. Directories are `0700`, named by the sha256 of the person's and of the workspace's IRI. Each record says `"schema":1`, and one person keeps at most 10,000 versions. Source declares `urn:cap:ui:workspace:read:*` and Sink `urn:cap:ui:workspace:write:*`, and the person in the name is checked against the caller's grant at runtime. The served page space binds the store under the data directory, `<data home>/workspaces`, and every live passkey session whose grant can write holds read and write on its own person's partition only (writers only: a read-only invite gets no workspace grant, neither the read nor the save of its own partition), the write lapsing with the session's write bound (then a fresh sign-in restores it). Both need the session's proof of possession (`Gonk-Proof`, ledger #4543), as every other browser write does: a cookie alone neither reads nor saves a workspace. An anonymous caller, or a page another site navigated from, holds no workspace grant. `chrono` 0.4 is a direct dependency (it was already in the graph through ikigai-ui 0.7, on ikigai-core 0.5). Gonk pages over ikigai-ui's Pages and the `/workspace/` route (proposal 16) are not in this change.
  - **Upgrade:** new state only. Nothing older exists to read, and nothing existing changes shape.
- The Layers page offers its post form again to a signed-in person whose passkey grants posting (from an operator's report; a follow-up to ledger #4543). Since writes were bound to the signed-in browser, a page load carries no proof of possession, so the say scope reaches the page only as its unproven marker. The page asked whether the capability *allows* posting rather than whether it *offers* it, so every layer told such a person "Your passkey's grant doesn't include posting here" and drew no form. It now offers the form on the marker; the post itself still needs the signed request, as before.
  - **Upgrade: nothing to do.** Nothing persisted changes.
- The session answer (`/auth/session`) names the signed-in person (ledger #4745, from an operator's report): `person: { "iri": …, "label": … }`, the same person a write through the HTTP door is stamped with and the label an item that person authors reads as. Before, it named only the passkey (`label`), so a page keeping per-person state could not recognize the caller's own items from a second device, whose passkey has its own label. Every passkey of one person answers the same `person`, on the local and the public listener; `label` and every other field stay as they were. `person` grants nothing: authority is still the session's `scopes`. A passkey that names no person answers no `person` field at all, never null or an invented IRI.
  - **Upgrade: nothing to do.** Nothing persisted changes: each enrolled passkey has named its person since ledger #4305, and a passkey from before people answers the person the migration gave it.
- On Linux with glibc, gonk defaults to two malloc arenas at startup to reduce retained
  memory after concurrent allocation bursts (ledger #4743). An operator's arena setting
  still wins. Nothing persisted changes.

- The Dashboard's Cache tab opens again for an operator signed in in a browser (ledger #4731, from an operator's report). Since writes were bound to the signed-in browser (ledger #4543), a request without a proof of possession, which includes every page navigation, kept only reads, so the Cache tab's `urn:cap:kernel:inspect` was dropped and the tab answered "Your grant doesn't include this page". That scope stays proof-bound: the tab shows the names of what other callers have read, and a copied session cookie must not see them. Instead the tab's page now draws a sentence where the panel goes, saying the tab needs this browser's sign-in, and the page's script asks for the panel and its parts with the same `Gonk-Proof` it signs writes with. The panel and its parts asked with the cookie alone are still refused. With scripts off the tab cannot load, and its sentence says so. No other page reads under a scope an unproven request drops: the browse roots' owner resource (`urn:cap:gonk:browse:roots`) is plain text for the CLI, not a page.
  - **Upgrade: nothing to do.** Nothing persisted changes.
- A door line now says how long its request queued for the store (ledger #4721, #4729): `wait=`, the milliseconds the request's store evaluations waited for a slot, summed over every hub read the request made, on the HTTP, socket and QUIC doors alike. A read that did not queue writes `wait=0`; a request that made no store evaluation (a cached read, a static page) writes no `wait=`. So a slow line says whether it was slow because it queued behind other work or because its own work was slow. Moves ikigai-log to 0.15.1, ikigai-store to 0.7.2 and ikigai-ledger to 0.27.2; 0.27.2 also makes a listing sorted by one timestamp read only its page's candidates.
  - **Upgrade: nothing to do.** Door lines gain an optional column; existing log segments are not rewritten, and no configuration changes.
- Moved to ikigai-core 0.5.7 (ledger #4677, the core 0.5 cascade): every ikigai dependency is on its core 0.5 release, so the graph links one core, and clean reuse is on by default. ikigai-ledger 0.27.1 fixes cross-ledger links, which now carry the ledger and the number: this delivers the fix to an operator's report. The served catalog gains the ledger's `ledger-wait`, `ledger-offers`, `ledger-transition` and `ledger-sweep-replays`.
  - **Upgrade: nothing to do.** No persisted shape changes (the ledger store, `clients`, `grants` and `sessions` files read as before).
- A ledger's lifecycle (`/l/{ledger}/lifecycle`), doctor (`/l/{ledger}/doctor`) and label-group (`/l/{ledger}/group/label/{label}`) pages now update themselves (ledger #4682, stage 2). They poll the ledger's revision token from stage 1 (`/l/{ledger}/rev`, every 15 s). Only when the token moves do they fetch the page again and redraw their one part (`#lifecycle`, `#doctor`, `#group-page`). The redraw follows the ledger page's rules: it is held while a person is in the middle of a decision, it keeps focus and the scroll position, and it says the update once.
  - **Upgrade: nothing to do.** The token is computed on each ask, so nothing is stored.
- The sign-in answers no longer carry the session token (ledger #4542, found by the token audit #4514). `/auth/login`, `/auth/add-grant` and `/auth/reassert` set the token in the `HttpOnly` session cookie and also answered it in the JSON body as `session`. Any script on the page could read the body, and so could anything that logs response bodies, which undid what `HttpOnly` is for. The body now names the session only by `sessionId`, the token's SHA-256, which authorizes nothing.
  - **Upgrade: nothing to do.** `gonk/sessions.json` does not change, and the cookies of sessions already open keep working. gonk's own pages have not read `session` from these answers since ledger #1591; they rely on the cookie. A client that read the token from the body must now take it from the answer's `Set-Cookie` (`gonk_session=…`).
- Every mounted peer has a stable sector IRI, and every call to it is recorded (ledger #4555, epic #4553). A `gonk.mount` line may end in `sector=<name>`, giving `urn:iki:gonk:sector:name:<name>`, or in `sector=<IRI>`. With neither, the sector is the peer's configured name: the last part of its certificate directory, or the stem of its socket's file name. It stays the same across restarts and certificate rotation. Nothing derives from it yet. Each call a mount sends its peer writes a `urn:iki:gonk:class:PeerCall` entry into the log segment, naming the peer, its sector, the verb, the outcome and the duration. Only a `Sink` or `Delete` entry also names the caller's principal; a `Source`, `Exists` or `Meta` entry (a read, including the `Meta` a mount asks first) names no principal and no other identifier of the caller (ledger #4560), and no setting changes that. The startup banner and a failed dial's stderr line name the sector too.
  - **Upgrade:** the configuration only gains an optional word, so an older `gonk.mount` line loads unchanged and gets the default sector. Nothing persisted changes shape.
- The tables keyed by a client fingerprint (`clients.json`, the `clients/` directory, the grants a fingerprint reaches in `grants.json`, the participants graph, the onboarding fold) now carry the rule for that key in a comment: the key is one peer's view of a principal, to be treated as opaque. Never assume another peer sees the same string (ledger #4555). No behavior changes.

- Most-relevant-first ordering is no longer refused because the word index miscounted (ledger #4448, #4438). Through ikigai-store 0.6.3, a ledger's first index build could overlap writes and leave its index one document high. The ledger's completeness check then refused `sort=relevance` until a restart. gonk now requires ikigai-store 0.6.4, which fixes the count.
  - **Upgrade: every enrolled index rebuilds once on the first start.** 0.6.4 raises the index format from 1 (what ikigai-store 0.6.2 wrote) to 3, so the store discards each ledger's old index on open and rebuilds it from the store in the background. Nothing is lost: the index is derived. Measured on a debug build, the rebuild took 1.6 seconds for a ledger of 5,000 items (10,000 titles and bodies, bodies of about 1 KiB) and 13 seconds for 50,000 items. A release build is faster. While a ledger's index rebuilds, its searches still answer by scanning and the page says that most relevant ordering is not available. Most relevant ordering works again once the rebuild finishes. The rebuilt index takes about 370 bytes per item on disk.
- An item page lists the item's agent sessions (ledger #3024): an "Agent sessions" panel with one row per session summary the ledger holds for the item, newest first: session id, when it was recorded, machine, harness, model, exit status, wall-clock time, turns, and input, cached input, cache creation and output tokens. Read from the ledger's own `item:{id}:sessions` face under the viewer's grant; nothing is totaled or priced. A field the harness did not report reads "not reported", never 0; a session posted with no summary is not listed; an item with none has no panel; and a grant that does not reach the session graph reads the ledger's refusal as a sentence.
- A tenant can export its whole ledger graph, however large, under its own read grant (ledger #3649): `Source urn:iki:gonk:export:graph` with `graph=<iri>` streams every quad of that one named graph from one snapshot as N-Quads, a 64 KiB chunk at a time. Before, a tenant's scoped SPARQL read was refused past 100,000 quads or 16 MiB, and the store's dump needs the broad read no tenant may hold. The caller needs the read token for exactly that graph, which a ledger's Read, Audit, Worker, Write, Delete and Purge grants all hold. The raw-read rule applies at every door as it does to the store's scoped reads, and a call that rule narrows is streamed under the narrower grant rather than collected. The stream is cut into windows of at most 100,000 quads and 16 MiB, further bounded by the caller's answer grants, and each window must be produced within the caller's time budget. The streamed total has no ceiling beyond those per-window bounds: a 5,000,000-quad ledger is about 928 MiB. A window past a bound ends the stream with an error, so a failed export is never mistaken for a complete one. At most two exports read at once; a third is refused RetryAfter.
- The Layers page's unread cursors and feed subscriptions follow the person after the people upgrade (ledger #4436). Before people they were keyed by the passkey IRI, so after the upgrade every layer read as unread and the subscriptions were gone. A person now adopts the entries of every passkey that names it: the larger cursor per layer, and the union of the subscriptions. They are written under the person at the next save. The passkeys' entries stay for a downgrade, and what was adopted is recorded in `layers-view/cursors-adopted.json` and `layers-view/subscription-adopted.json`.

### Fixed

- **A sign-out no longer says it worked when the sessions file cannot be written, or when the
  browser sent two session cookies (ledger #5514).** When `gonk/sessions.json` could not be
  written (a read-only folder, a full disk, or a file the server could not read at start), a
  sign-out ended the sessions in memory only and still answered `{"signedOut":true}`, so a
  restart of gonk brought them back. `/auth/logout` and `/auth/logout-all` (and the passkey
  resource's own `logout`) now answer `"signedOut": false, "notSaved": true` and a `message`
  saying that the sessions ended now and come back if gonk restarts before the file can be
  written; the status (200) and the cleared cookie are as before. When the browser sent more
  than one `gonk_session` cookie, the server used neither and still answered `signedOut`: it
  now ends neither session, clears its cookie, and answers `"signedOut": false,
  "severalCookies": true` and a `message` saying nothing was signed out and that signing in
  again fixes it. The page shows that sentence as an alert after it reloads, never "signed
  out". `ikigai-gonk passkey logout` already told the truth: the line it writes to the audit
  log ends the sessions again after a restart.
  - **Upgrade from older versions:** nothing to do; nothing stored, no route and no grant
    changes.

## 0.1.3

- Optional arguments now report invalid values that previously selected a default silently. Omitting an argument still selects its default. No stored data changes.
