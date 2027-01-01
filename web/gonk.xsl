<?xml version="1.0"?>
<xsl:stylesheet version="1.0"
  xmlns:xsl="http://www.w3.org/1999/XSL/Transform"
  xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
  xmlns:ledger="https://ikigai-rs.dev/ns/ledger#"
  xmlns:dcterms="http://purl.org/dc/terms/"
  xmlns:view="urn:iki:gonk:view#">
<!--
  ⚠ This comment is INSIDE the root element on purpose: xrust refuses a stylesheet whose
  first node is a comment ("not an XSLT stylesheet").

  gonk's HTML face: ONE stylesheet, dispatching on rdf:type.

  The input is a <view:page> envelope around a resource's graph face as RDF/XML
  (src/render.rs). Each subject's primary type is written as its element name, so
  `match="ledger:Item"` and `match="ledger:Comment"` ARE the type dispatch.

  ⚠ Authored to xrust's SUBSET of XSLT 1.0, measured (src/render.rs has the table):
  no xsl:variable, no xsl:key, no attribute value templates beyond {@name}, no
  predicates in match patterns, no absolute paths from inside a nested template, no
  xsl:sort inside for-each. So every dynamic attribute is xsl:attribute, every sort
  is on apply-templates, and everything a template would otherwise compute arrives as
  a view:* literal on the subject it describes.

  ⚠ No `{` or `}` in any literal attribute value: they are AVT delimiters.
-->
  <xsl:output method="html" omit-xml-declaration="yes"/>
  <!-- ⚠ A space between two elements is <xsl:value-of select="' '"/>, never
       <xsl:text> </xsl:text> and never &#160;: xrust 2.2 drops a whitespace-only xsl:text
       (it never preserves xsl:text) and any text node of only no-break spaces (its test is
       str::trim), so either renders as nothing and two words run together (ledger #1693).
       A space INSIDE other text (<xsl:text> · </xsl:text>) survives.
       tests/xsl_spaces_1693.rs refuses the two dropped shapes. -->

  <xsl:template match="/">
    <xsl:apply-templates select="view:page"/>
  </xsl:template>

  <!-- ============================================================ the shell -->

  <xsl:template match="view:page">
    <xsl:choose>
      <xsl:when test="@full = 'true'">
        <!-- data-theme is auto here; src/render.rs::render writes `theme=` from a chooser with no
             script. ikigai-ui's shell script applies a remembered choice over auto. -->
        <html lang="en" data-theme="auto">
          <head>
            <meta charset="utf-8"/>
            <meta name="viewport" content="width=device-width, initial-scale=1"/>
            <!-- Ledger #375: this server process's instance id, `<meta name='gonk-instance'>`,
                 written here by src/render.rs::render. web/gonk.js compares it with /instance. -->
            <xsl:comment>gonk-instance</xsl:comment>
            <!-- htmx's configuration, set once (UI conventions D7) and pinned by
                 tests/htmx_config_1958.rs. allowScriptTags:false: htmx 2.0.4 would otherwise
                 run a <script> inside swapped content, a src= one included, which CSP's
                 script-src 'self' does not stop for a same-origin path (ledger #1948, #1958).
                 Nothing gonk swaps carries a script: the two scripts are in this head, which a
                 swap never takes. includeIndicatorStyles:false: htmx would inject a <style>
                 element, which the CSP refuses; gonk styles no indicator. -->
            <meta name="htmx-config"><xsl:attribute name="content">{"includeIndicatorStyles":false,"allowEval":false,"allowScriptTags":false}</xsl:attribute></meta>
            <!-- Ledger #3238: a resolved name's interim page refreshes at once to its target
                 (WCAG H76), with a visible link in the body for a browser that does not. -->
            <xsl:if test="@refresh">
              <meta http-equiv="refresh"><xsl:attribute name="content">0; url=<xsl:value-of select="@refresh"/></xsl:attribute></meta>
            </xsl:if>
            <title><xsl:value-of select="@title"/> · gonk</title>
            <!-- The shared tokens first (urn:iki:ui:tokens.css), so gonk's layout wins a tie. -->
            <link rel="stylesheet" href="/static/tokens.css"/>
            <link rel="stylesheet" href="/static/gonk.css"/>
            <!-- A page that hosts another family's faces links that family's own stylesheet
                 (urn:repo:style, through the /k/ adapter). Withheld when the caller could
                 not read it, so the page does not paint itself with a 403. -->
            <xsl:if test="@stylesheet">
              <link rel="stylesheet"><xsl:attribute name="href"><xsl:value-of select="@stylesheet"/></xsl:attribute></link>
            </xsl:if>
            <!-- …and that family's LAYOUT sheet (urn:repo:style:layout, ikigai-browse 0.4.2+),
                 which is the one that makes its markup legible: the theme above only colors
                 the hl- classes inside a file view. Same gate, same reason. Ledger #441. -->
            <xsl:if test="@layout-stylesheet">
              <link rel="stylesheet"><xsl:attribute name="href"><xsl:value-of select="@layout-stylesheet"/></xsl:attribute></link>
            </xsl:if>
            <!-- Ledger #3841: the session answer ikigai-ui's shell reads (Pages::session's meta).
                 Once its writeSeconds is 0 the shell disables every control inside a
                 [data-ui-write] mark below, with a note; a caller with no passkey session gets a
                 404 there, and nothing changes. -->
            <meta name="ikigai-ui-session" content="/auth/session"/>
            <!-- Without defer, so the theme is on <html> before the first paint (D14). -->
            <script src="/static/shell.js"></script>
            <script src="/static/htmx.min.js" integrity="sha384-HGfztofotfshcF7+8n44JQL2oJmowVChPTg48S+jvZoztPfvwD79OC/LTtG6dMp+" defer="defer"></script>
            <!-- Ledger #4577: the proof-of-possession client gonk.js and workspace.js share. -->
            <script src="/static/proof.js" defer="defer"></script>
            <script src="/static/gonk.js" defer="defer"></script>
            <!-- Ledger #3379: the deployment's own stylesheets and scripts (src/page_assets.rs),
                 LAST in the head, so a stylesheet wins a tie and a script, deferred after gonk.js,
                 runs once gonk's own behavior is wired. Left out in safe mode (?safe=1). The gate
                 before them is the per-browser toggle: it reloads with ?safe=1 before they load. -->
            <xsl:if test="view:page-assets and not(@safe = 'true')">
              <script src="/static/gonk-safe.js"></script>
              <xsl:if test="view:page-assets/view:page-style">
                <xsl:comment> This deployment's own stylesheets (its gonk.page.style lines), not gonk's. Load the page with ?safe=1 to see it without them. </xsl:comment>
                <xsl:apply-templates select="view:page-assets/view:page-style"/>
              </xsl:if>
              <xsl:if test="view:page-assets/view:page-script">
                <xsl:comment> This deployment's own scripts (its gonk.page.script lines), not gonk's. Load the page with ?safe=1 to see it without them. </xsl:comment>
                <xsl:apply-templates select="view:page-assets/view:page-script"/>
              </xsl:if>
            </xsl:if>
          </head>
          <body>
            <a class="skip" href="#main">Skip to content</a>
            <header class="top">
              <div class="bar-where">
                <a class="brand" href="/">gonk</a>
                <xsl:apply-templates select="view:ledger-menu"/>
              </div>
              <div id="auth" class="auth">
                <span id="auth-who" class="who" hidden="hidden"></span>
                <button id="auth-login" type="button" class="quiet" hidden="hidden">Sign in with passkey</button>
                <button id="auth-reassert" type="button" class="quiet" hidden="hidden">Reopen writes with passkey</button>
                <button id="auth-logout" type="button" class="quiet" hidden="hidden">Sign out on all devices</button>
                <a id="auth-localhost" class="note" hidden="hidden">Passkeys need localhost</a>
              </div>
              <!-- ikigai-ui's theme chooser: src/render.rs::render puts its markup here. -->
              <xsl:comment>theme-chooser</xsl:comment>
              <nav class="bar-pages" aria-label="Pages">
                <xsl:apply-templates select="view:nav-group"/>
                <xsl:apply-templates select="view:withheld"/>
              </nav>
            </header>
            <!-- A deployment's own pages (ledger #3279), quieter than gonk's navigation and named
                 as add-ons in words. A face's page shows the same row in gonk's bar
                 (src/face_frame.rs). No gonk.face line, no row. -->
            <xsl:if test="view:face-link">
              <nav class="addons" aria-label="Add-ons">
                <span class="addons-label">Add-ons</span>
                <ul class="addons-list"><xsl:apply-templates select="view:face-link"/></ul>
              </nav>
            </xsl:if>
            <!-- Ledger #375: shown by web/gonk.js when /instance answers an id other than the
                 one this page was served with, and said once in #status. Hidden with no script,
                 since nothing then compares. -->
            <p id="moved" class="moved" hidden="hidden">gonk has restarted since this page loaded, so what it shows may be out of date. <a id="moved-reload" href="">Reload this page</a></p>
            <xsl:apply-templates select="view:first-passkey"/>
            <section id="enrol" class="panel enrol" hidden="hidden" aria-labelledby="enrol-title">
              <h2 id="enrol-title">Create a passkey for this server</h2>
              <p>This link carries a one-time invite. Creating the passkey enrolls it under the grant the invite names; after that, signing in with it gives this browser that grant.</p>
              <!-- Signed in, the invite's grant is added to the passkey signed in with by default
                   (ledger #3388), confirmed by that passkey; creating a new one is the other
                   choice. web/gonk.js shows this, and the Label field only for a new passkey. -->
              <p id="enrol-signed-in" hidden="hidden">You are signed in. Adding the invite's grant to the passkey you are signed in with keeps its other grants and asks that passkey to confirm (its fingerprint, face or PIN), then signs you in again with the wider grant. No other passkey changes.</p>
              <form id="enrol-form" class="row" data-ui-write="">
                <fieldset id="enrol-choice" hidden="hidden">
                  <legend>What should this invite do?</legend>
                  <label><input type="radio" name="enrol-mode" id="enrol-add" value="add" checked="checked"/> Add its grant to the passkey you are signed in with</label>
                  <label><input type="radio" name="enrol-mode" id="enrol-create" value="create"/> Create a new passkey</label>
                </fieldset>
                <span id="enrol-new" class="row">
                  <label for="enrol-label">Label</label>
                  <input id="enrol-label" name="label" type="text" autocomplete="off" placeholder="e.g. laptop Touch ID"/>
                </span>
                <button type="submit" id="enrol-submit">Create passkey</button>
              </form>
            </section>
            <!-- A page may state what it shows in the one live region (`@page-status`): the
                 Harness page's filtered rules (ledger #3787). Or what a form's POST did, when the
                 page it answers with says (an inquiry action, ledger #3695). Empty otherwise. -->
            <div id="status" class="flash-area" role="status" aria-live="polite"><xsl:choose><xsl:when test="@status-message"><p><xsl:attribute name="class">flash <xsl:value-of select="@status-kind"/></xsl:attribute><xsl:value-of select="@status-message"/></p></xsl:when><xsl:when test="@page-status != ''"><p class="flash"><xsl:if test="@page-status-announce = 'true'"><xsl:attribute name="data-announce"></xsl:attribute></xsl:if><xsl:value-of select="@page-status"/></p></xsl:when></xsl:choose></div>
            <!-- ★ Ledger #4543: a signed-in write is signed by the page's script with the key the
                 sign-in bound, so with script off a form's change is refused. Said here, before
                 anyone submits, never left to a silent failure. -->
            <noscript><p class="note">Changes need this page's script: with script off, you can read every page, and a form that changes anything will not save.</p></noscript>
            <main id="main">
              <xsl:call-template name="body"/>
            </main>
            <xsl:apply-templates select="view:page-assets"/>
          </body>
        </html>
      </xsl:when>
      <xsl:otherwise>
        <xsl:call-template name="body"/>
      </xsl:otherwise>
    </xsl:choose>
  </xsl:template>

  <!-- A section this caller's grant does not reach was left out of the header (ledger #446,
       src/web.rs::withholds). One generic sentence, never which section; signed out or signed
       in is web/gonk.js's call from /auth/session, like the sign-in notices below; its own
       attribute, so a page's sign-in notice is still the one `[data-signin-notice]`. -->
  <xsl:template match="view:withheld">
    <span class="note withheld" data-withheld-notice="true">
      <span class="signed-out"><xsl:value-of select="@signed-out"/></span>
      <span class="signed-in" hidden="hidden"><xsl:value-of select="@signed-in"/></span>
    </span>
  </xsl:template>

  <!-- No passkey is enrolled, so a sign-in cannot succeed (ledger #1847, src/web.rs::nav_with).
       Plain text with no script, since the command works without one. web/gonk.js points the
       sign-in buttons at it and takes it down once an invite link is open or a passkey exists. -->
  <xsl:template match="view:first-passkey">
    <p id="first-passkey" class="first-passkey">No passkey is enrolled on this server yet, so signing in cannot work. First, where this server runs, run <code><xsl:value-of select="@command"/></code>, then open the link it prints. The localhost link works in a browser on that machine; when a public origin is configured, the public link it also prints works from any browser.</p>
  </xsl:template>

  <!-- The header's ledger picker (ledger #1888, src/web.rs::ledger_menu). Every value here is
       computed there: the set is the ledgers the caller may read, in `default`-then-by-name
       order. No counts: they cost every page a read per ledger, so they are on /l only.

       ★ A menu of LINKS, never a navigating <select> (WCAG 3.2.2): without a script it is this
       <details>, which opens and closes on its own; web/gonk.js replaces the <summary> with a
       disclosure button (aria-expanded, aria-controls) and adds Escape and a click outside.
       One readable ledger is its name and no menu. The filter is drawn only past
       web::MENU_FILTER_PAST ledgers and stays hidden until the script that runs it is here. -->
  <xsl:template match="view:ledger-menu">
    <nav class="ledgers" aria-label="Ledgers">
      <xsl:choose>
        <xsl:when test="@single = 'true'">
          <span class="ledger-only"><xsl:text>Ledger:</xsl:text><xsl:value-of select="' '"/><xsl:apply-templates select="view:menu-ledger" mode="only"/></span>
        </xsl:when>
        <xsl:otherwise>
          <details class="ledger-menu" data-ledger-menu="true">
            <summary class="ledger-summary"><xsl:value-of select="@label"/></summary>
            <div id="ledger-panel" class="ledger-panel">
              <xsl:if test="@filter = 'true'">
                <div class="ledger-filter" data-ledger-filter="true" hidden="hidden">
                  <label for="ledger-filter">Filter ledgers</label>
                  <input id="ledger-filter" type="search" autocomplete="off" spellcheck="false" aria-describedby="ledger-filter-status"/>
                  <p id="ledger-filter-status" class="note"></p>
                </div>
              </xsl:if>
              <ul class="ledger-list">
                <xsl:apply-templates select="view:menu-project | view:menu-ledger"/>
              </ul>
              <a class="all-ledgers">
                <xsl:attribute name="href"><xsl:value-of select="@all-href"/></xsl:attribute>
                <xsl:if test="@all-current = 'true'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if>
                <xsl:text>All ledgers</xsl:text>
              </a>
            </div>
          </details>
        </xsl:otherwise>
      </xsl:choose>
    </nav>
  </xsl:template>

  <xsl:template match="view:menu-project">
    <li class="ledger-project" data-ledger-project="true">
      <a class="project-link"><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute>Project: <xsl:value-of select="@name"/></a>
      <ul class="ledger-list project-members"><xsl:apply-templates select="view:menu-ledger"/></ul>
    </li>
  </xsl:template>

  <xsl:template match="view:menu-ledger">
    <li>
      <xsl:attribute name="data-ledger-name"><xsl:value-of select="@name"/></xsl:attribute>
      <a class="ledger-link">
        <xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute>
        <xsl:if test="@current = 'true'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if>
        <xsl:value-of select="@name"/>
      </a>
    </li>
  </xsl:template>

  <xsl:template match="view:menu-ledger" mode="only">
    <a class="ledger-link">
      <xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute>
      <xsl:if test="@current = 'true'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if>
      <xsl:value-of select="@name"/>
    </a>
  </xsl:template>

  <xsl:template match="view:nav-group">
    <div class="nav-group">
      <xsl:attribute name="data-group"><xsl:value-of select="@name"/></xsl:attribute>
      <span class="nav-group-label"><xsl:attribute name="id">nav-group-<xsl:value-of select="@name"/></xsl:attribute><xsl:choose><xsl:when test="@name = 'work'">Work</xsl:when><xsl:when test="@name = 'outside'">Outside</xsl:when><xsl:otherwise>Tools</xsl:otherwise></xsl:choose></span>
      <ul class="nav-group-list"><xsl:attribute name="aria-labelledby">nav-group-<xsl:value-of select="@name"/></xsl:attribute><xsl:for-each select="*"><li><xsl:apply-templates select="."/></li></xsl:for-each></ul>
    </div>
  </xsl:template>

  <xsl:template match="view:sparql-link">
    <a class="navlink"><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:if test="@current = 'true' or ../../@view = 'sparql'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if><xsl:value-of select="@label"/></a>
  </xsl:template>

  <!-- The browse family's entry point, present only when this caller may read a root
       (src/web.rs::nav). A link into a refusal is worse than no link. -->
  <xsl:template match="view:browse">
    <a class="navlink"><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:if test="@current = 'true' or ../../@view = 'browse' or ../../@view = 'roots'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if><xsl:value-of select="@label"/></a>
  </xsl:template>

  <!-- The Harness page (ledger #3721, src/harness.rs), offered beside Browse on its rule. -->
  <xsl:template match="view:harness-link">
    <a class="navlink"><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:if test="@current = 'true' or ../../@view = 'harness'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if><xsl:value-of select="@label"/></a>
  </xsl:template>

  <!-- The review queue, present only when this caller may read a root AND may decide
       (src/queue.rs::offers_queue). Ledger #444 settled the label: it names the THING,
       because the page shows the whole pipeline and "Review" is already the file face's
       button that RUNS a pass.

       ⚠ The badge beside it is the armed trigger's ONLY liveness signal (ledger #466), not
       decoration: `watch()` catches up at startup and then lives on a thread nothing else
       observes, so a depth that stops falling is the whole symptom of a dead watcher. It
       polls rather than blinking — the web-demo nav clock's shape, at the interval
       src/queue.rs::BADGE_EVERY names, so the number and the cadence are the Rust side's
       and not this file's.

       ★ `hx-sync="this:drop"` (ledger #947): a tick that comes while this badge's last poll
       is still in flight is DROPPED, not queued. htmx's default queues the last one, so a poll
       slower than the interval ran back to back forever, and every one of them was work the
       server did again. -->
  <xsl:template match="view:queue">
    <a class="navlink"><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:if test="@current = 'true' or ../../@view = 'queue'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if><xsl:if test="@depth-url"><xsl:attribute name="aria-describedby">queue-state</xsl:attribute></xsl:if><xsl:value-of select="@label"/><xsl:if test="@depth-url">
      <span class="count-slot"><span class="queue-badge" data-ui-quiet="" hx-swap="innerHTML" hx-sync="this:drop">
        <xsl:attribute name="hx-get"><xsl:value-of select="@depth-url"/></xsl:attribute>
        <xsl:attribute name="hx-trigger">load, every <xsl:value-of select="@every"/></xsl:attribute>
      </span>
      </span><span id="queue-state" hidden="hidden"></span>
    </xsl:if></a>
  </xsl:template>

  <!-- The badge's own answer: one number, one state word as a class, and the depth
       resource's whole sentence. `stuck` is the one a person is looking for — armed, not
       empty, nothing running — so it and `error` are also words a person can see.

       The sentence is the link's description as well as the pointer's tooltip (ledger #1651):
       a `title` on a span reaches no keyboard, touch or screen reader. `#queue-state` is hidden,
       which keeps it out of the link's name, and a description may still point at it. It sits
       outside the swapped badge so that the link never points at nothing, and each poll replaces
       it out of band. The Queue page says the same sentence on screen, one tap away.

       ⚠ Two things ride along that are NOT the number (ledger #469, and both are computed
       in src/queue.rs — this file decides nothing):

       `@activity` draws a spark: a pass running now, or one that ended inside the window
       the server measures against its own poll interval. Without it a pass shorter than the
       cadence is invisible, which is the whole complaint — the depth was 0 before it and 0
       after it, and the badge had nothing to say either time.

       `@rev` is the queue's whole state as one token. web/gonk.js compares it with the
       previous poll's and, when it differs, tells the findings list there is news. It is an
       attribute rather than markup because the badge must not know what a list looks
       like. -->
  <xsl:template name="queue-badge">
    <span>
      <xsl:attribute name="class">badge-depth <xsl:value-of select="@kind"/></xsl:attribute>
      <xsl:attribute name="title"><xsl:value-of select="@title"/></xsl:attribute>
      <xsl:if test="@rev"><xsl:attribute name="data-rev"><xsl:value-of select="@rev"/></xsl:attribute></xsl:if>
      <xsl:if test="@activity">
        <span aria-hidden="true">
          <xsl:attribute name="class">spark <xsl:value-of select="@activity"/></xsl:attribute>
        </span>
      </xsl:if>
      <!-- Two numbers (ledger #496): findings waiting for a human in the serious set, and
           the rest — minted and counted, not queued. Both computed in src/queue.rs; the
           tooltip's sentence says which is which, so the split is readable and not only
           visible. -->
      <span class="sr-only">, </span>
      <xsl:if test="@kind = 'stuck' or @kind = 'error'">
        <span class="state"><xsl:value-of select="@kind"/></span><span class="sr-only">, </span>
      </xsl:if>
      <span class="serious"><xsl:value-of select="@count"/></span><span class="sr-only"> serious</span>
      <xsl:if test="@other">
        <span class="sr-only">, </span><span class="other"><xsl:text>+</xsl:text><xsl:value-of select="@other"/></span><span class="sr-only"> other</span>
      </xsl:if>
    </span>
    <span id="queue-state" hidden="hidden" hx-swap-oob="true"><xsl:value-of select="@title"/></span>
  </xsl:template>

  <xsl:template match="view:ledger" mode="option">
    <option>
      <xsl:attribute name="value"><xsl:value-of select="@name"/></xsl:attribute>
      <xsl:if test="@current = 'true'"><xsl:attribute name="selected">selected</xsl:attribute></xsl:if>
      <xsl:value-of select="@name"/>
    </option>
  </xsl:template>

  <!-- Ledger #4130: under a search, the order the ledger's word index can give, as a link
       that says what it does; or, when the index cannot answer, a sentence that says so. -->
  <xsl:template match="view:relevance">
    <p class="relevance">
      <a hx-target="#ledger" hx-swap="outerHTML">
        <xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute>
        <xsl:attribute name="hx-get"><xsl:value-of select="@items-url"/></xsl:attribute>
        <xsl:attribute name="hx-push-url"><xsl:value-of select="@href"/></xsl:attribute>
        <xsl:value-of select="."/>
      </a>
    </p>
  </xsl:template>

  <xsl:template match="view:relevance-off">
    <p class="note relevance-off"><xsl:value-of select="."/></p>
  </xsl:template>

  <xsl:template match="view:flash">
    <p>
      <xsl:attribute name="class">flash <xsl:value-of select="@kind"/></xsl:attribute>
      <xsl:value-of select="."/>
    </p>
  </xsl:template>

  <!-- The flash as web/gonk.js writes one into #status: a refusal is an alert. -->
  <xsl:template match="view:flash" mode="announce">
    <p>
      <xsl:attribute name="class">flash <xsl:value-of select="@kind"/></xsl:attribute>
      <xsl:choose>
        <xsl:when test="@kind = 'error'"><xsl:attribute name="role">alert</xsl:attribute></xsl:when>
        <xsl:otherwise><xsl:attribute name="data-announce"></xsl:attribute></xsl:otherwise>
      </xsl:choose>
      <xsl:value-of select="."/>
    </p>
  </xsl:template>

  <!-- Where a shell's rows go: a comment src/render.rs::splice replaces with the rows it
       rendered in chunks. A comment because it is the one node that can stand inside any
       element without being markup, and because xrust writes xsl:comment verbatim. Each
       view applies the slot by NAME (`view:slot[@name = '…']`, a filter xrust honors —
       measured 2026-09-26), so a page carries exactly one marker for each slot it cut. -->
  <xsl:template match="view:slot">
    <xsl:comment>gonk-slot:<xsl:value-of select="@name"/></xsl:comment>
  </xsl:template>

  <xsl:template name="body">
    <xsl:choose>
      <xsl:when test="@view = 'group'"><xsl:call-template name="group-page"/></xsl:when>
      <xsl:when test="@view = 'ledger'"><xsl:call-template name="ledger"/></xsl:when>
      <xsl:when test="@view = 'facet'">
        <xsl:if test="@full = 'true'">
          <h1>Labels and priority counts</h1>
          <p><a><xsl:attribute name="href"><xsl:value-of select="@back"/></xsl:attribute>Back to the filtered list</a></p>
        </xsl:if>
        <xsl:apply-templates select="view:facet"/>
      </xsl:when>
      <xsl:when test="@view = 'item'"><xsl:call-template name="item"/></xsl:when>
      <xsl:when test="@view = 'lifecycle'"><xsl:apply-templates select="view:lifecycle"/></xsl:when>
      <xsl:when test="@view = 'doctor'"><xsl:apply-templates select="view:doctor"/></xsl:when>
      <xsl:when test="@view = 'gone'"><xsl:call-template name="gone"/></xsl:when>
      <xsl:when test="@view = 'resolution'"><xsl:apply-templates select="view:resolution"/></xsl:when>
      <xsl:when test="@view = 'jump'"><xsl:apply-templates select="view:jump"/></xsl:when>
      <xsl:when test="@view = 'refusal'"><xsl:apply-templates select="view:refusal"/></xsl:when>
      <xsl:when test="@view = 'sparql'"><xsl:call-template name="sparql"/></xsl:when>
      <xsl:when test="@view = 'browse'"><xsl:call-template name="browse"/></xsl:when>
      <xsl:when test="@view = 'roots'"><xsl:call-template name="roots"/></xsl:when>
      <xsl:when test="@view = 'github'"><xsl:call-template name="github"/></xsl:when>
      <xsl:when test="@view = 'ledgers'"><xsl:call-template name="ledgers"/></xsl:when>
      <xsl:when test="@view = 'dashboard'"><xsl:call-template name="dashboard"/></xsl:when>
      <!-- Ledger #5268: the decision page. src/decision.rs writes its section and body, every
           item text escaped there, into this one slot (`decision::section`, ledger #5269: the
           same markup /decision/rows answers). -->
      <xsl:when test="@view = 'decision'">
        <xsl:apply-templates select="view:slot[@name = 'decision']"/>
      </xsl:when>
      <xsl:when test="@view = 'queue'"><xsl:call-template name="queue"/></xsl:when>
      <xsl:when test="@view = 'queue-badge'"><xsl:call-template name="queue-badge"/></xsl:when>
      <xsl:when test="@view = 'results'"><xsl:apply-templates select="view:results"/></xsl:when>
      <xsl:when test="@view = 'layers'"><xsl:call-template name="layers"/></xsl:when>
      <xsl:when test="@view = 'onboard'"><xsl:call-template name="onboard"/></xsl:when>
      <xsl:when test="@view = 'layer'"><xsl:call-template name="layer"/></xsl:when>
      <xsl:when test="@view = 'layers-wait'"><xsl:call-template name="layers-wait"/></xsl:when>
      <xsl:when test="@view = 'layers-count'"><xsl:call-template name="layers-count"/></xsl:when>
      <xsl:when test="@view = 'layers-say'"><xsl:call-template name="layers-say"/></xsl:when>
      <xsl:when test="@view = 'layers-ask'"><xsl:call-template name="layers-ask"/></xsl:when>
      <xsl:when test="@view = 'feed'"><xsl:call-template name="feed"/></xsl:when>
      <xsl:when test="@view = 'views'"><xsl:call-template name="views"/></xsl:when>
      <xsl:when test="@view = 'harness'"><xsl:call-template name="harness"/></xsl:when>
      <xsl:when test="@view = 'inquiry'"><xsl:call-template name="inquiry"/></xsl:when>
      <!-- A CHUNK (ledger #519): rows and nothing else, rendered apart from the shell that
           holds their slot and spliced in by src/render.rs. Every row template below reads
           only its own element, which is what makes a chunk's rows render as the page's. -->
      <xsl:when test="@view = 'chunk'">
        <xsl:apply-templates select="view:chart"/>
        <xsl:apply-templates select="view:agent-panel"/>
        <xsl:apply-templates select="view:facet-term"/>
        <xsl:apply-templates select="view:finding"/>
        <xsl:apply-templates select="view:group"/>
        <xsl:apply-templates select="view:batch"/>
        <xsl:apply-templates select="view:walk-group"/>
        <xsl:apply-templates select="view:entry"/>
        <xsl:apply-templates select="view:tuple"/>
        <xsl:apply-templates select="view:receipt"/>
        <!-- An outgoing-link group's rows carry their ledger's landing rank (#3226), zero
             padded so a text sort is a numeric one; listing rows carry none and tie on it. -->
        <xsl:apply-templates select="rdf:RDF/ledger:Item">
          <xsl:sort select="view:landing"/>
          <xsl:sort select="dcterms:modified" order="descending"/>
        </xsl:apply-templates>
      </xsl:when>
      <xsl:otherwise>
        <section class="panel empty-state">
          <h1><xsl:value-of select="@title"/></h1>
          <xsl:if test="@message">
            <p><xsl:value-of select="@message"/></p>
          </xsl:if>
          <xsl:apply-templates select="view:signin"/>
        </section>
      </xsl:otherwise>
    </xsl:choose>
  </xsl:template>

  <!--
    A caller whose grant does not reach this page (ledger #739): src/web.rs `Lacking`, the one
    shape every page that can say so shares. Two sentences and a footnote, and the
    signed-out one is what shows: no capability IRI is the first thing anybody reads.

    ★ Which sentence shows is web/gonk.js's call, from the same `/auth/session` answer that
    draws "Signed in as …" in the header — a page is a read, and `ikigai-web` hands the
    principal to writes only. So the signed-in half arrives hidden, and so does the button
    (the script shows it where a passkey can actually be used, as it does the header's).
  -->
  <xsl:template match="view:signin">
    <div class="signin-notice" data-signin-notice="true">
      <p class="signed-out">
        <xsl:value-of select="@signed-out"/>
        <xsl:value-of select="' '"/>
        <button type="button" class="signin-here" hidden="hidden">Sign in with passkey</button>
      </p>
      <div class="signed-in" hidden="hidden">
        <p><xsl:value-of select="@signed-in"/></p>
        <details class="grant-needed">
          <summary>The grant this needs</summary>
          <ul>
            <xsl:for-each select="view:need">
              <li><code><xsl:value-of select="@iri"/></code> — <xsl:value-of select="@for"/></li>
            </xsl:for-each>
          </ul>
        </details>
      </div>
    </div>
  </xsl:template>

  <!--
    The page a browser NAVIGATING to an error gets (ledger #2021, src/refusal.rs): the same
    shell as every page, the status unchanged (the door keeps it; this is only the body). Three
    kinds, decided in Rust from the request:
    - signin: a refusal signing in may cure. The sentence, and the passkey sign-in button,
      hidden until web/gonk.js knows a passkey can be used here (as the header's is). Signing
      in reloads the page, so the browser lands on the address it asked for.
    - grant: signed in, and the grant does not reach the page. The sentence, then the grant it
      needs, last; nothing offers a sign-in, which would cure nothing.
    - error: anything else. The status as the heading, and the message.
    Focus (D13): the heading is focusable and autofocused, so a page with no script still puts
    a screen reader on it; web/gonk.js moves focus to the sign-in button once it shows it. The
    heading and the button are each described by the sentence, so whichever has focus, the
    refusal is read with it.
  -->
  <xsl:template match="view:refusal">
    <section class="panel refusal" data-refusal="true" aria-labelledby="refusal-title">
      <xsl:attribute name="data-kind"><xsl:value-of select="@kind"/></xsl:attribute>
      <!-- Ledger #3811: a 502, 503 or 504 a GET navigated to (src/refusal.rs::reloads), which
           web/gonk.js loads again with ikigai-ui's backoff, saying so in #status. Not on a 500. -->
      <xsl:if test="@reload = 'true'">
        <xsl:attribute name="data-reload">true</xsl:attribute>
        <xsl:attribute name="data-retry-after-ms"><xsl:value-of select="@retry-after-ms"/></xsl:attribute>
      </xsl:if>
      <h1 id="refusal-title" tabindex="-1" autofocus="autofocus">
        <xsl:if test="@sentence"><xsl:attribute name="aria-describedby">refusal-sentence</xsl:attribute></xsl:if>
        <xsl:value-of select="@heading"/>
      </h1>
      <xsl:if test="@sentence">
        <p id="refusal-sentence"><xsl:value-of select="@sentence"/></p>
      </xsl:if>
      <xsl:if test="@kind = 'signin'">
        <div class="signin-notice" data-signin-notice="true">
          <p>
            <button type="button" class="signin-here" hidden="hidden" aria-describedby="refusal-sentence">Sign in with passkey</button>
          </p>
          <p class="note">Signing in brings you back to this page.</p>
        </div>
      </xsl:if>
      <xsl:if test="@grant">
        <p class="grant-needed">The grant it needs: <code><xsl:value-of select="@grant"/></code></p>
      </xsl:if>
    </section>
  </xsl:template>

  <!-- ============================================================ layers -->

  <!--
    The Layers page (ledger #1675, src/layers_view.rs): every layer the CONFIGURED identity
    reads at its layer door, and one layer's entries. Everything here is computed in Rust and
    arrives as attributes; the page reads gonk's copy, never the door.

    ★ Live: a hidden `view:watch` element asks /layers/~/wait a few seconds after it lands (a
    short poll, ledger #1705: it holds no connection between asks) and is replaced by the
    answer (outerHTML), which carries the next one; what changed comes OUT OF BAND (new entries
    before the first, a task layer's lists, the overview's rows, the banner, and one sentence for
    the live region). A failed ask is re-armed by web/gonk.js with a backoff, and
    `#layers-reconnect` says so in words, once.
    ★ Color is never the only signal: "New" is a word, an unread count is a number and a word.
  -->
  <!-- The header's Layers link and its unread count (ledger #1700). The count is TEXT in the
       link's accessible name ("Layers, 3 new"): the number shows, and the comma and the word are
       there for a screen reader (`sr-only`). The first poll is at load; each answer is a new
       badge carrying the next (`every`, the Queue badge's cadence, src/layers_view.rs::Count),
       so a failed poll is simply tried again and nothing here keeps a timer of its own. The
       first badge asks at load AND every interval, so a first poll that fails is tried again
       too (ledger #1705); the answer replaces it, and its timer with it. A failed poll is not
       a message (data-ui-quiet, which ikigai-ui's shell script reads): the badge retries on its own.
       ★ The sentence goes to #status, OUTSIDE the link, so it never becomes part of the link's
       name; the count's answer adds it (out of band) only when the count rose. -->
  <xsl:template match="view:layers-link">
    <a class="navlink"><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:if test="@current = 'true' or ../../@view = 'layers'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if><xsl:value-of select="@label"/><xsl:if test="@count-url">
      <span class="count-slot"><span class="layers-badge" data-ui-quiet="" hx-swap="outerHTML" hx-sync="this:drop">
        <xsl:attribute name="hx-get"><xsl:value-of select="@count-url"/></xsl:attribute>
        <xsl:attribute name="hx-trigger">load, every <xsl:value-of select="@every"/></xsl:attribute>
      </span></span>
    </xsl:if></a>
  </xsl:template>

  <!-- The RDF Toolbox (ledger #2021), present only when this server serves one: a
       gonk.toolbox.dist line (src/web.rs::nav_with, Web::toolbox). The toolbox is its own page
       with its own script and CSP, so this is an ordinary link: a full navigation, never a swap. -->
  <!-- Ledger #3379: a deployment's own stylesheet and script, linked by the head above. -->
  <xsl:template match="view:page-style">
    <link rel="stylesheet" data-gonk-deployment="style"><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute></link>
  </xsl:template>
  <xsl:template match="view:page-script">
    <script defer="defer" data-gonk-deployment="script"><xsl:attribute name="src"><xsl:value-of select="@src"/></xsl:attribute></script>
  </xsl:template>
  <!-- …and the footer that says so, on every page that has them, with safe mode one link away
       (a query flag, which works with no script) and, with a script, a per-browser toggle
       (web/gonk.js wires #safe-toggle; web/gonk-safe.js honors it). -->
  <xsl:template match="view:page-assets">
    <footer id="deployment-note" class="deployment-note">
      <xsl:choose>
        <xsl:when test="../@safe = 'true'">
          <p><strong>Safe mode</strong>: this page is shown without this deployment's <xsl:value-of select="substring-after(@adds, 'its ')"/>, as gonk draws it alone. <a class="safe-leave" href="?">Show it with them</a></p>
        </xsl:when>
        <xsl:otherwise>
          <p>This deployment adds <xsl:value-of select="@adds"/> to gonk's pages. If something looks or works wrong, <a class="safe-enter" href="?safe=1">load this page in safe mode</a>, without them, to see whether it is gonk or the deployment.</p>
        </xsl:otherwise>
      </xsl:choose>
      <p><button id="safe-toggle" type="button" class="quiet" hidden="hidden">Use safe mode on every page in this browser</button></p>
    </footer>
  </xsl:template>

  <!-- A deployment's own pages (ledger #3199, src/face.rs), one link per `gonk.face`, named by
       the face's name: an item of the add-on row. -->
  <xsl:template match="view:face-link">
    <li><a><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:value-of select="@name"/></a></li>
  </xsl:template>

  <xsl:template match="view:toolbox-link">
    <a class="navlink"><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:if test="@current = 'true' or ../../@view = 'toolbox'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if><xsl:value-of select="@label"/></a>
  </xsl:template>

  <!-- The Views page (ledger #2099, src/views_page.rs), offered only to a caller whose grant
       reads the views declaration (src/web.rs::nav_with). An ordinary link, beside Layers. -->
  <xsl:template match="view:dashboard-link">
    <a class="navlink"><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:if test="@current = 'true'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if><xsl:value-of select="@label"/></a>
  </xsl:template>

  <!-- What waits for the caller's decision (ledger #5283, src/web.rs::nav_with). -->
  <xsl:template match="view:decision-link">
    <a class="navlink"><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:if test="@current = 'true'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if><xsl:value-of select="@label"/></a>
  </xsl:template>

  <!-- Feeds (ledger #3285, src/layers_view.rs), on the Layers link's rule (src/web.rs::nav_with). -->
  <xsl:template match="view:feeds-link">
    <a class="navlink"><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:if test="@current = 'true'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if><xsl:value-of select="@label"/></a>
  </xsl:template>

  <!-- The inquiry client (ledger #3695, src/inquiry.rs), offered to a holder of its read token. -->
  <xsl:template match="view:inquiry-link">
    <a class="navlink"><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:if test="@current = 'true'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if><xsl:value-of select="@label"/></a>
  </xsl:template>

  <xsl:template match="view:views-link">
    <a class="navlink"><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:if test="@current = 'true'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if><xsl:value-of select="@label"/></a>
  </xsl:template>

  <xsl:template name="layers-count">
    <span class="layers-badge" data-ui-quiet="" hx-swap="outerHTML" hx-sync="this:drop">
      <xsl:if test="@url">
        <xsl:attribute name="hx-get"><xsl:value-of select="@url"/></xsl:attribute>
        <xsl:attribute name="hx-trigger">every <xsl:value-of select="@every"/></xsl:attribute>
      </xsl:if>
      <xsl:if test="@count"><span class="sr-only">, </span><span class="layers-count"><xsl:value-of select="@count"/></span><span class="sr-only"> new</span></xsl:if>
    </span>
    <xsl:if test="@announce">
      <div id="status" hx-swap-oob="beforeend"><p class="ui-sr-only"><xsl:value-of select="@announce"/></p></div>
    </xsl:if>
    <xsl:apply-templates select="view:kind-new"/>
  </xsl:template>

  <xsl:template match="view:notice">
    <p>
      <xsl:attribute name="class">flash <xsl:value-of select="@kind"/></xsl:attribute>
      <xsl:value-of select="."/>
      <xsl:if test="@config">
        <code class="config-line"><xsl:value-of select="@config"/></code>
      </xsl:if>
    </p>
  </xsl:template>

  <xsl:template match="view:watch">
    <div class="layers-watch" data-ui-quiet="" hidden="hidden" hx-swap="outerHTML">
      <xsl:attribute name="hx-get"><xsl:value-of select="@url"/></xsl:attribute>
      <xsl:attribute name="hx-trigger"><xsl:value-of select="@trigger"/></xsl:attribute>
    </div>
  </xsl:template>

  <!-- Onboarding (ledger #2009, src/onboard.rs): offered only when this server onboards nodes
       and the caller's grant reads the page (src/onboard.rs::offers_page). -->
  <xsl:template match="view:onboard-link">
    <a class="navlink"><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:if test="@current = 'true' or ../../@view = 'onboard'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if><xsl:value-of select="@label"/></a>
  </xsl:template>

  <!-- The Onboard page: read-only. An approval is a command on the owner's socket, never a
       button here (Brian, 2026-10-22: the controller key is used on plasma only), so a pending
       request shows the command to copy. -->
  <xsl:template name="onboard">
    <section class="panel onboard" aria-labelledby="onboard-title">
      <h1 id="onboard-title"><xsl:value-of select="@title"/></h1>
      <xsl:if test="@note"><p class="note"><xsl:value-of select="@note"/></p></xsl:if>
      <xsl:if test="@error"><p class="note" role="alert"><xsl:value-of select="@error"/></p></xsl:if>
      <xsl:if test="@restart"><p class="note" data-announce=""><xsl:value-of select="@restart"/></p></xsl:if>
      <xsl:if test="@host-unread"><p class="note" data-announce=""><xsl:value-of select="@host-unread"/></p></xsl:if>
      <xsl:if test="not(@note)">
        <h2 id="onboard-pending-title">Waiting for approval</h2>
        <p class="note">Approve on this machine, from a terminal: the command is beside each request.</p>
        <xsl:choose>
          <xsl:when test="view:onboard-request">
            <ul class="onboard-list" aria-labelledby="onboard-pending-title">
              <xsl:apply-templates select="view:onboard-request"/>
            </ul>
          </xsl:when>
          <xsl:otherwise><p class="empty">No enrollment requests are waiting.</p></xsl:otherwise>
        </xsl:choose>
        <h2 id="onboard-entitlements-title">Entitlements</h2>
        <xsl:choose>
          <xsl:when test="view:onboard-entitlement">
            <ul class="onboard-list" aria-labelledby="onboard-entitlements-title">
              <xsl:apply-templates select="view:onboard-entitlement"/>
            </ul>
          </xsl:when>
          <xsl:otherwise><p class="empty">No entitlements have been said.</p></xsl:otherwise>
        </xsl:choose>
      </xsl:if>
    </section>
  </xsl:template>

  <xsl:template match="view:onboard-request">
    <li class="onboard-row">
      <p>
        <strong><xsl:value-of select="@name"/></strong>
        <xsl:if test="@kinds != ''"><xsl:text> (</xsl:text><xsl:value-of select="@kinds"/><xsl:text>)</xsl:text></xsl:if>
        <xsl:text>: </xsl:text>
        <xsl:value-of select="@verdict"/>
        <xsl:if test="@reason != ''"><xsl:text>, </xsl:text><xsl:value-of select="@reason"/></xsl:if>
      </p>
      <p class="note">Request <code class="iri"><xsl:value-of select="@id"/></code>, certificate <code class="iri"><xsl:value-of select="@fingerprint"/></code></p>
      <xsl:if test="@verdict = 'pending'">
        <p>Approve with <code><xsl:value-of select="@approve"/></code></p>
      </xsl:if>
    </li>
  </xsl:template>

  <xsl:template match="view:onboard-entitlement">
    <li class="onboard-row">
      <p>
        <strong><xsl:value-of select="@principal"/></strong>
        <xsl:text>: </xsl:text>
        <xsl:value-of select="@verdict"/>
        <xsl:if test="@reason != ''"><xsl:text>, </xsl:text><xsl:value-of select="@reason"/></xsl:if>
      </p>
      <p class="note">Entry <code class="iri"><xsl:value-of select="@entry"/></code></p>
    </li>
  </xsl:template>

  <!-- The Layers page as tabs by kind (ledger #3883, src/layers_view.rs, src/layer_kinds.rs):
       each tab is a resource and a plain link, `aria-current` on the one shown, in a `nav`
       landmark, so the page works with no script and every tab has a URL. No ARIA tablist.
       A tab's "new" mark is words in its name (", new messages", `sr-only`) and a dot that is
       `aria-hidden`: the dot's presence is the signal, never its color (WCAG 1.4.1). The marks
       are updated by the header's count, out of band (`view:kind-new` below). -->
  <xsl:template name="layers">
    <section class="panel layers" aria-labelledby="layers-title">
      <h1 id="layers-title"><xsl:choose><xsl:when test="@heading"><xsl:value-of select="@heading"/></xsl:when><xsl:otherwise><xsl:value-of select="@title"/></xsl:otherwise></xsl:choose></h1>
      <xsl:apply-templates select="view:signin"/>
      <div id="layers-banner"><xsl:apply-templates select="view:notice"/></div>
      <xsl:if test="@me">
        <p class="note">The door says this page reads and posts as <code class="iri"><xsl:value-of select="@me"/></code>, <xsl:value-of select="@me-kind"/>.</p>
      </xsl:if>
      <xsl:if test="view:layer-kind">
        <nav class="layer-kinds" aria-label="Layer kinds">
          <ul>
            <xsl:apply-templates select="view:layer-kind"/>
          </ul>
        </nav>
      </xsl:if>
      <xsl:if test="@empty"><p class="empty"><xsl:value-of select="@empty"/></p></xsl:if>
      <ul id="layers-list" class="layer-list">
        <xsl:if test="@tab"><xsl:attribute name="aria-label"><xsl:value-of select="@tab"/> layers</xsl:attribute></xsl:if>
        <xsl:apply-templates select="view:inquiries-row | view:layer-row"/>
      </ul>
      <p id="layers-live" class="note live"></p>
      <p id="layers-reconnect" class="note live"></p>
      <xsl:apply-templates select="view:watch"/>
    </section>
  </xsl:template>

  <xsl:template match="view:layer-kind">
    <li>
      <a>
        <xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute>
        <xsl:if test="@current = 'true'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if>
        <xsl:value-of select="@label"/>
        <span>
          <xsl:attribute name="id">layers-kind-new-<xsl:value-of select="@key"/></xsl:attribute>
          <xsl:call-template name="kind-new-mark"/>
        </span>
      </a>
    </li>
  </xsl:template>

  <!-- A tab's "new" mark, from the header count's answer on the Layers page (`kinds=1`):
       swapped into the tab's own span, so the link and its focus stay where they are. -->
  <xsl:template match="view:kind-new">
    <span hx-swap-oob="true">
      <xsl:attribute name="id">layers-kind-new-<xsl:value-of select="@key"/></xsl:attribute>
      <xsl:call-template name="kind-new-mark"/>
    </span>
  </xsl:template>

  <xsl:template name="kind-new-mark">
    <xsl:if test="@new = 'true'"><span class="sr-only">, new messages</span><span class="kind-new" aria-hidden="true"></span></xsl:if>
  </xsl:template>

  <xsl:template match="view:layer-inquiry-link">
    <p>Read these entries in <a><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:value-of select="."/></a>.</p>
  </xsl:template>

  <xsl:template match="view:inquiry-note">
    <p><xsl:value-of select="."/></p>
  </xsl:template>

  <!-- The inquiry client's five layers as one row (ledger #5401): the three pages a person
       uses, each link named by where it goes, and the counts in words, never by color alone.
       The Waiting inquiries and Spam links carry their own new count inside the link, so it
       is part of the link's accessible name (ledger #5499). -->
  <xsl:template match="view:inquiries-row">
    <li class="layer-row inquiries-row">
      <h2 class="layer-name">Inquiries</h2>
      <p class="layer-facts">
        <span>
          <xsl:attribute name="class">unread <xsl:if test="@has-unread = 'true'">has-unread</xsl:if></xsl:attribute>
          <xsl:value-of select="@unread"/>
        </span>
      </p>
      <p class="note"><xsl:value-of select="@waiting"/></p>
      <ul class="inquiry-pages">
        <li><a><xsl:attribute name="href"><xsl:value-of select="@pending-href"/></xsl:attribute>Waiting inquiries<xsl:if test="@pending-unread != ''"><span><xsl:attribute name="class">unread <xsl:if test="@pending-has-unread = 'true'">has-unread</xsl:if></xsl:attribute>, <xsl:value-of select="@pending-unread"/></span></xsl:if></a></li>
        <li><a><xsl:attribute name="href"><xsl:value-of select="@spam-href"/></xsl:attribute>Spam<xsl:if test="@spam-unread != ''"><span><xsl:attribute name="class">unread <xsl:if test="@spam-has-unread = 'true'">has-unread</xsl:if></xsl:attribute>, <xsl:value-of select="@spam-unread"/></span></xsl:if></a></li>
        <li><a><xsl:attribute name="href"><xsl:value-of select="@confirmed-href"/></xsl:attribute>Confirmed spam</a></li>
      </ul>
    </li>
  </xsl:template>

  <xsl:template match="view:layer-row">
    <li class="layer-row">
      <h2 class="layer-name">
        <a><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:value-of select="@label"/></a>
        <span class="note"> (<xsl:value-of select="@name"/>)</span>
      </h2>
      <p class="layer-facts">
        <span>
          <xsl:attribute name="class">unread <xsl:if test="@has-unread = 'true'">has-unread</xsl:if></xsl:attribute>
          <xsl:value-of select="@unread"/>
        </span>
        <xsl:if test="@when != ''">
          <xsl:text> · last entry </xsl:text>
          <time><xsl:attribute name="datetime"><xsl:value-of select="@datetime"/></xsl:attribute><xsl:value-of select="@when"/></time>
        </xsl:if>
      </p>
      <p class="note"><xsl:value-of select="@model"/>. <xsl:value-of select="@verbs"/></p>
      <xsl:apply-templates select="view:layer-inquiry-link"/>
    </li>
  </xsl:template>

  <xsl:template name="layer">
    <section class="panel layer" aria-labelledby="layer-title">
      <p class="crumbs"><a href="/layers">Layers</a></p>
      <h1 id="layer-title"><xsl:value-of select="@title"/></h1>
      <xsl:apply-templates select="view:signin"/>
      <div id="layers-banner"><xsl:apply-templates select="view:notice"/></div>
      <xsl:if test="@model"><p class="note"><xsl:value-of select="@model"/>. <xsl:value-of select="@verbs"/></p></xsl:if>
      <xsl:if test="@me">
        <p class="note">The door says this page reads and posts as <code class="iri"><xsl:value-of select="@me"/></code>, <xsl:value-of select="@me-kind"/>.</p>
      </xsl:if>
      <xsl:if test="@no-post"><p class="note"><xsl:value-of select="@no-post"/></p></xsl:if>
      <xsl:if test="@feed-filter"><p class="note"><xsl:value-of select="@feed-filter"/><xsl:text> · </xsl:text><a href="/feed">Change the filter on Feeds</a></p></xsl:if>
      <xsl:if test="@reading"><p class="note"><xsl:value-of select="@reading"/></p></xsl:if>
      <xsl:apply-templates select="view:layer-inquiry-link | view:inquiry-note"/>
      <xsl:apply-templates select="view:say"/>
      <p id="layers-live" class="note live"></p>
      <p id="layers-reconnect" class="note live"></p>
      <!-- `@entries` is true, false (read, and empty) or pending (not read yet: the list is
           drawn empty so the poll's entries have somewhere to land, ledger #1718). -->
      <xsl:if test="@entries">
        <h2 id="entries-title">Entries, newest first</h2>
        <xsl:if test="@older-unread"><p class="note"><xsl:value-of select="@older-unread"/></p></xsl:if>
        <xsl:if test="@entries = 'false'"><p class="empty">Nothing has been said here yet.</p></xsl:if>
        <ol id="layer-entries" class="entries" aria-labelledby="entries-title">
          <xsl:apply-templates select="view:slot[@name = 'entries']"/>
        </ol>
      </xsl:if>
      <xsl:if test="@tuplespace">
        <h2 id="tuples-title">Pending, newest first</h2>
        <ol id="layer-tuples" class="entries" aria-labelledby="tuples-title">
          <xsl:apply-templates select="view:slot[@name = 'tuples']"/>
        </ol>
        <h2 id="receipts-title">Recent takes, newest first</h2>
        <ol id="layer-receipts" class="entries" aria-labelledby="receipts-title">
          <xsl:apply-templates select="view:slot[@name = 'receipts']"/>
        </ol>
      </xsl:if>
      <xsl:apply-templates select="view:watch"/>
    </section>
  </xsl:template>

  <!-- One entry of a channel (`view:entry`) or one pending tuple (`view:tuple`): its heading is
       a link to itself, so every entry is one Tab stop and has an address. A tuple whose offer
       is about an item of this gonk's ledgers links to that item in its own ledger
       (`@item-href`, built from the store's answer, never from the layer; ledger #1856). -->
  <xsl:template match="view:entry"><xsl:call-template name="entry-card"/></xsl:template>
  <xsl:template match="view:tuple"><xsl:call-template name="entry-card"/></xsl:template>

  <xsl:template name="entry-card">
    <li class="entry">
      <xsl:attribute name="id"><xsl:value-of select="@anchor"/></xsl:attribute>
      <article>
        <xsl:attribute name="aria-labelledby"><xsl:value-of select="@anchor"/>-head</xsl:attribute>
        <h3 class="entry-head">
          <xsl:attribute name="id"><xsl:value-of select="@anchor"/>-head</xsl:attribute>
          <a class="entry-link"><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:value-of select="@kind-label"/> from <xsl:value-of select="@who"/></a>
          <xsl:if test="@new = 'true'"><span class="badge new"><span class="sr-only">, </span>New</span></xsl:if>
        </h3>
        <p class="entry-meta">
          <time><xsl:attribute name="datetime"><xsl:value-of select="@datetime"/></xsl:attribute><xsl:value-of select="@when"/></time>
          <xsl:text> · number </xsl:text><xsl:value-of select="@seq"/>
          <xsl:if test="@reply-href">
            <xsl:text> · in reply to </xsl:text>
            <a><xsl:attribute name="href"><xsl:value-of select="@reply-href"/></xsl:attribute><xsl:value-of select="@reply-label"/></a>
          </xsl:if>
          <xsl:if test="@supersedes-href">
            <xsl:text> · replaces </xsl:text>
            <a><xsl:attribute name="href"><xsl:value-of select="@supersedes-href"/></xsl:attribute><xsl:value-of select="@supersedes-label"/></a>
          </xsl:if>
          <xsl:if test="@about-label">
            <xsl:text> · about </xsl:text>
            <xsl:choose>
              <xsl:when test="@about-href"><a class="entry-about"><xsl:attribute name="href"><xsl:value-of select="@about-href"/></xsl:attribute>an entry of <xsl:value-of select="@about-label"/></a></xsl:when>
              <xsl:otherwise>an entry of <xsl:value-of select="@about-label"/></xsl:otherwise>
            </xsl:choose>
          </xsl:if>
          <xsl:if test="@addressed-to"><xsl:text> · addressed to </xsl:text><xsl:value-of select="@addressed-to"/></xsl:if>
          <xsl:if test="@offer"><xsl:text> · about the offer </xsl:text><code><xsl:value-of select="@offer"/></code></xsl:if>
          <xsl:if test="@item-href"><xsl:text> · tracked here as </xsl:text><a class="entry-item"><xsl:attribute name="href"><xsl:value-of select="@item-href"/></xsl:attribute><xsl:value-of select="@item-label"/></a></xsl:if>
        </p>
        <xsl:if test="@title"><p class="entry-title"><xsl:value-of select="@title"/></p></xsl:if>
        <xsl:if test="@repository or @severity">
          <p class="entry-meta">
            <xsl:if test="@repository">
              <xsl:text>Repository: </xsl:text>
              <xsl:choose>
                <xsl:when test="@repository-href"><a><xsl:attribute name="href"><xsl:value-of select="@repository-href"/></xsl:attribute><xsl:if test="starts-with(@repository-href, 'https://github.com/')"><xsl:attribute name="target">_blank</xsl:attribute><xsl:attribute name="rel">noopener noreferrer</xsl:attribute></xsl:if><xsl:value-of select="@repository"/><xsl:if test="starts-with(@repository-href, 'https://github.com/')"><span class="sr-only"> (opens in a new tab)</span></xsl:if></a></xsl:when>
                <xsl:otherwise><code><xsl:value-of select="@repository"/></code></xsl:otherwise>
              </xsl:choose>
            </xsl:if>
            <xsl:if test="@repository and @severity"><xsl:text> · </xsl:text></xsl:if>
            <xsl:if test="@severity"><xsl:text>Severity: </xsl:text><span class="severity"><xsl:value-of select="@severity"/></span></xsl:if>
          </p>
        </xsl:if>
        <xsl:if test="@file-name">
          <p class="entry-file">
            <xsl:text>File </xsl:text><code><xsl:value-of select="@file-name"/></code>
            <xsl:text>, </xsl:text><xsl:value-of select="@media-type"/>
            <xsl:text>, </xsl:text><xsl:value-of select="@size"/>
            <xsl:text>. </xsl:text>
            <a>
              <xsl:attribute name="href"><xsl:value-of select="@download-href"/></xsl:attribute>
              <xsl:attribute name="download"><xsl:value-of select="@file-name"/></xsl:attribute>
              <xsl:text>Download </xsl:text><xsl:value-of select="@file-name"/>
            </a>
            <span class="note"> (checked against its size and its digest, <code class="iri"><xsl:value-of select="@digest"/></code>, before it is sent)</span>
          </p>
        </xsl:if>
        <!-- A layer entry's references link by CONTEXT (ledger #1856): `view:body/@linkify` is
             src/render.rs::layer_refs's value, built from who wrote it and the ledgers this gonk
             holds, never `default` by assumption and never a name from the layer. -->
        <xsl:if test="view:body"><div class="body"><xsl:attribute name="data-linkify"><xsl:value-of select="view:body/@linkify"/></xsl:attribute><xsl:value-of select="view:body"/></div></xsl:if>
        <!-- Its body as Markdown (ledger #3281): `render::entry_markdown`'s fragment, references
             already linked, so it carries no data-linkify. `view:body` above is the text as
             written, for a body over that function's bounds. -->
        <xsl:if test="view:rendered"><div class="body markdown"><xsl:copy-of select="view:rendered/node()"/></div></xsl:if>
        <xsl:if test="@answer-href">
          <p class="entry-actions"><a><xsl:attribute name="href"><xsl:value-of select="@answer-href"/></xsl:attribute>Reply<span class="sr-only"> to the <xsl:value-of select="@kind-label"/> from <xsl:value-of select="@who"/>, number <xsl:value-of select="@seq"/></span></a></p>
        </xsl:if>
        <xsl:apply-templates select="view:ask"/>
      </article>
    </li>
  </xsl:template>

  <xsl:template match="view:receipt">
    <li class="entry receipt">
      <p>
        <strong><xsl:value-of select="@taker"/></strong>
        <xsl:text> took </xsl:text><xsl:value-of select="@what"/>
        <xsl:text>, </xsl:text>
        <time><xsl:attribute name="datetime"><xsl:value-of select="@datetime"/></xsl:attribute><xsl:value-of select="@when"/></time>
        <xsl:text> (number </xsl:text><xsl:value-of select="@seq"/><xsl:text>)</xsl:text>
        <xsl:if test="@item-href"><xsl:text> · tracked here as </xsl:text><a class="entry-item"><xsl:attribute name="href"><xsl:value-of select="@item-href"/></xsl:attribute><xsl:value-of select="@item-label"/></a></xsl:if>
        <xsl:if test="@new = 'true'"><span class="badge new"><span class="sr-only">, </span>New</span></xsl:if>
      </p>
    </li>
  </xsl:template>

  <!-- The say form: a message or a question, and the entry it answers when one was chosen.
       It posts with htmx and is replaced by the answer: a fresh form, and the flash. -->
  <xsl:template match="view:say">
    <form data-ui-write="" id="say" class="say panel" method="post" hx-target="this" hx-swap="outerHTML" aria-labelledby="say-title">
      <xsl:attribute name="action"><xsl:value-of select="@action"/></xsl:attribute>
      <xsl:attribute name="hx-post"><xsl:value-of select="@action"/></xsl:attribute>
      <h2 id="say-title">Post to <xsl:value-of select="@label"/></h2>
      <fieldset class="row kind">
        <legend>Kind</legend>
        <label><input type="radio" name="kind" value="message" checked="checked"/> Message</label>
        <label><input type="radio" name="kind" value="question"/> Question</label>
      </fieldset>
      <xsl:if test="@reply-to">
        <input type="hidden" name="reply_to"><xsl:attribute name="value"><xsl:value-of select="@reply-to"/></xsl:attribute></input>
        <p class="note">
          <xsl:text>Replying to </xsl:text>
          <a><xsl:attribute name="href"><xsl:value-of select="@reply-href"/></xsl:attribute><xsl:value-of select="@reply-label"/></a>
          <xsl:text>. </xsl:text>
          <a><xsl:attribute name="href"><xsl:value-of select="@cancel-href"/></xsl:attribute>Do not reply to it</a>
        </p>
      </xsl:if>
      <label for="say-body">Text (Markdown)</label>
      <textarea id="say-body" name="body" rows="4" required="required"></textarea>
      <p class="row"><button type="submit">Post</button></p>
    </form>
  </xsl:template>

  <!-- A post's answer: a fresh form in place of the one that posted, and the flash. -->
  <xsl:template name="layers-say">
    <xsl:apply-templates select="view:say"/>
    <div id="status" hx-swap-oob="innerHTML">
      <p class="flash ok"><xsl:value-of select="@flash"/></p>
    </div>
  </xsl:template>

  <!-- A feed entry's question (ledger #3285): a native disclosure, so the form is out of the
       way until it is wanted and opens with no script. It goes to the viewer's OWN channel: a
       choice when the identity has several, named when it has one. Each form's fields carry the
       entry's id, so no two entries on a page share an id. -->
  <xsl:template match="view:ask">
    <details class="ask">
      <summary>Ask a question about this<span class="sr-only">, entry <xsl:value-of select="@entry"/></span></summary>
      <xsl:apply-templates select="." mode="form"/>
    </details>
  </xsl:template>

  <xsl:template match="view:ask" mode="form">
      <form data-ui-write="" class="say" method="post" hx-target="this" hx-swap="outerHTML">
        <xsl:attribute name="action"><xsl:value-of select="@action"/></xsl:attribute>
        <xsl:attribute name="hx-post"><xsl:value-of select="@action"/></xsl:attribute>
        <input type="hidden" name="feed"><xsl:attribute name="value"><xsl:value-of select="@feed"/></xsl:attribute></input>
        <input type="hidden" name="entry"><xsl:attribute name="value"><xsl:value-of select="@entry"/></xsl:attribute></input>
        <xsl:choose>
          <xsl:when test="@single = 'true'">
            <input type="hidden" name="channel"><xsl:attribute name="value"><xsl:value-of select="view:ask-channel/@name"/></xsl:attribute></input>
            <p class="note">The question goes to your own channel, <xsl:value-of select="view:ask-channel/@label"/>.</p>
          </xsl:when>
          <xsl:otherwise>
            <label><xsl:attribute name="for">ask-<xsl:value-of select="@entry"/>-channel</xsl:attribute>Ask in</label>
            <select name="channel"><xsl:attribute name="id">ask-<xsl:value-of select="@entry"/>-channel</xsl:attribute>
              <xsl:for-each select="view:ask-channel">
                <option><xsl:attribute name="value"><xsl:value-of select="@name"/></xsl:attribute><xsl:value-of select="@label"/></option>
              </xsl:for-each>
            </select>
          </xsl:otherwise>
        </xsl:choose>
        <label><xsl:attribute name="for">ask-<xsl:value-of select="@entry"/>-body</xsl:attribute>Your question (Markdown)</label>
        <textarea name="body" rows="3" required="required"><xsl:attribute name="id">ask-<xsl:value-of select="@entry"/>-body</xsl:attribute></textarea>
        <p class="row"><button type="submit">Ask</button></p>
      </form>
  </xsl:template>

  <!-- A question's answer: a fresh form, and the flash in the page's one status region. -->
  <xsl:template name="layers-ask">
    <xsl:apply-templates select="view:ask" mode="form"/>
    <div id="status" hx-swap-oob="innerHTML">
      <p class="flash ok"><xsl:value-of select="@flash"/></p>
    </div>
  </xsl:template>

  <!-- /feed (ledger #3285): every feed the identity reads. Plain forms, so Subscribe and a saved
       filter work with no script, and the answer is the page with what changed said above it. -->
  <xsl:template name="feed">
    <section id="feeds" class="panel layers" aria-labelledby="feeds-title">
      <xsl:attribute name="data-rev-src">/rev/feed</xsl:attribute>
      <xsl:attribute name="data-rev-at"><xsl:value-of select="@rev-at"/></xsl:attribute>
      <h1 id="feeds-title"><xsl:value-of select="@title"/></h1>
      <xsl:apply-templates select="view:signin"/>
      <div id="layers-banner"><xsl:apply-templates select="view:notice"/></div>
      <xsl:apply-templates select="view:flash" mode="announce"/>
      <xsl:apply-templates select="view:feeds-join"/>
      <xsl:if test="@empty"><p class="empty"><xsl:value-of select="@empty"/></p></xsl:if>
      <ul class="layer-list">
        <xsl:apply-templates select="view:feed-row"/>
      </ul>
    </section>
  </xsl:template>

  <!-- Join or leave a host's public feeds (ledger #3291): a plain POST, one sentence saying what
       it does, the button's name its visible words. -->
  <xsl:template match="view:feeds-join">
    <form data-ui-write="" class="feed-toggle" method="post">
      <xsl:attribute name="action"><xsl:value-of select="@action"/></xsl:attribute>
      <xsl:if test="@note != ''"><p class="note"><xsl:value-of select="@note"/></p></xsl:if>
      <button type="submit"><xsl:choose><xsl:when test="@state = 'joined'">Leave the public feeds</xsl:when><xsl:otherwise>Join the public feeds</xsl:otherwise></xsl:choose></button>
    </form>
  </xsl:template>

  <xsl:template match="view:feed-row">
    <li class="layer-row">
      <h2 class="layer-name">
        <xsl:choose>
          <xsl:when test="@href"><a><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:value-of select="@label"/></a></xsl:when>
          <xsl:otherwise><xsl:value-of select="@label"/></xsl:otherwise>
        </xsl:choose>
        <span class="note"> (<xsl:value-of select="@name"/>)</span>
      </h2>
      <p class="layer-facts">
        <xsl:choose>
          <xsl:when test="@newest-title">
            <xsl:text>Newest: </xsl:text><xsl:value-of select="@newest-title"/>
            <xsl:if test="@when != ''">
              <xsl:text> · </xsl:text>
              <time><xsl:attribute name="datetime"><xsl:value-of select="@datetime"/></xsl:attribute><xsl:value-of select="@when"/></time>
            </xsl:if>
          </xsl:when>
          <xsl:otherwise>Nothing has been published yet.</xsl:otherwise>
        </xsl:choose>
      </p>
      <form data-ui-write="" class="feed-toggle" method="post">
        <xsl:attribute name="action"><xsl:value-of select="@action"/></xsl:attribute>
        <input type="hidden" name="feed"><xsl:attribute name="value"><xsl:value-of select="@name"/></xsl:attribute></input>
        <input type="hidden" name="action"><xsl:attribute name="value"><xsl:choose><xsl:when test="@subscribed = 'true'">unsubscribe</xsl:when><xsl:otherwise>subscribe</xsl:otherwise></xsl:choose></xsl:attribute></input>
        <button type="submit"><xsl:choose><xsl:when test="@subscribed = 'true'">Unsubscribe<span class="sr-only"> from <xsl:value-of select="@label"/></span></xsl:when><xsl:otherwise>Subscribe<span class="sr-only"> to <xsl:value-of select="@label"/></span></xsl:otherwise></xsl:choose></button>
      </form>
      <xsl:if test="view:concept">
        <form data-ui-write="" class="feed-filter" method="post">
          <xsl:attribute name="action"><xsl:value-of select="@action"/></xsl:attribute>
          <input type="hidden" name="feed"><xsl:attribute name="value"><xsl:value-of select="@name"/></xsl:attribute></input>
          <input type="hidden" name="action" value="filter"/>
          <fieldset>
            <legend>Filter <xsl:value-of select="@label"/> by concept</legend>
            <p class="note">A checked concept includes everything under it. With none checked you get the whole feed.</p>
            <ul class="concepts"><xsl:apply-templates select="view:concept"/></ul>
          </fieldset>
          <p class="row"><button type="submit">Save the filter<span class="sr-only"> for <xsl:value-of select="@label"/></span></button></p>
        </form>
      </xsl:if>
    </li>
  </xsl:template>

  <xsl:template match="view:concept">
    <li>
      <label>
        <input type="checkbox" name="concept">
          <xsl:attribute name="value"><xsl:value-of select="@iri"/></xsl:attribute>
          <xsl:if test="@checked = 'true'"><xsl:attribute name="checked">checked</xsl:attribute></xsl:if>
        </input>
        <xsl:value-of select="@label"/>
      </label>
      <xsl:if test="view:concept"><ul class="concepts"><xsl:apply-templates select="view:concept"/></ul></xsl:if>
    </li>
  </xsl:template>

  <!-- The poll's answer: the next watcher in place of this one, and what changed, out of
       band. Only parts an open page has are sent: a task layer's lists, a channel's new
       entries (before the first), the overview's rows. -->
  <xsl:template name="layers-wait">
    <xsl:apply-templates select="view:watch"/>
    <xsl:if test="@banner">
      <div id="layers-banner" hx-swap-oob="innerHTML"><xsl:apply-templates select="view:notice"/></div>
    </xsl:if>
    <xsl:if test="@announce">
      <p id="layers-live" hx-swap-oob="innerHTML"><xsl:value-of select="@announce"/></p>
      <div id="status" hx-swap-oob="beforeend"><p class="ui-sr-only"><xsl:value-of select="@announce"/></p></div>
    </xsl:if>
    <xsl:if test="@entries">
      <ol hx-swap-oob="afterbegin:#layer-entries"><xsl:apply-templates select="view:slot[@name = 'entries']"/></ol>
    </xsl:if>
    <xsl:if test="@tuplespace">
      <ol id="layer-tuples" class="entries" aria-labelledby="tuples-title" hx-swap-oob="true"><xsl:apply-templates select="view:slot[@name = 'tuples']"/></ol>
      <ol id="layer-receipts" class="entries" aria-labelledby="receipts-title" hx-swap-oob="true"><xsl:apply-templates select="view:slot[@name = 'receipts']"/></ol>
    </xsl:if>
    <xsl:if test="@rows">
      <ul id="layers-list" class="layer-list" hx-swap-oob="true"><xsl:apply-templates select="view:inquiries-row | view:layer-row"/></ul>
    </xsl:if>
  </xsl:template>

  <!-- ============================================================ views -->

  <!-- /views (ledger #2099, src/views_page.rs): the named views IN FORCE, the views space's
       status, and for a caller holding the declaration's write token one form per view and
       one to add a view. Every form is a plain POST to /views/save answered with this page and
       the verdict at its top, so it works the same without a script. A caller without the
       token gets no forms at all, not disabled ones. -->
  <xsl:template name="views">
    <section id="views" class="panel views" aria-labelledby="views-title">
      <xsl:attribute name="data-rev-src">/rev/views</xsl:attribute>
      <xsl:attribute name="data-rev-at"><xsl:value-of select="@rev-at"/></xsl:attribute>
      <h1 id="views-title"><xsl:value-of select="@title"/></h1>
      <xsl:apply-templates select="view:flash" mode="announce"/>
      <p class="note"><xsl:value-of select="@intro"/></p>
      <xsl:apply-templates select="view:views-status"/>
      <xsl:apply-templates select="view:notice"/>
      <h2 id="views-list-title">Views in force</h2>
      <xsl:if test="@empty"><p class="empty"><xsl:value-of select="@empty"/></p></xsl:if>
      <xsl:if test="@listed = 'true'">
        <div class="table-wrap">
          <table aria-labelledby="views-list-title">
            <thead>
              <tr><th scope="col">Name</th><th scope="col">Kind</th><th scope="col">Target</th><th scope="col">Resolves at</th></tr>
            </thead>
            <tbody>
              <xsl:apply-templates select="view:view-rule"/>
            </tbody>
          </table>
        </div>
      </xsl:if>
      <xsl:if test="@editable = 'true'">
        <xsl:if test="@listed = 'true'">
          <h2 id="views-edit-title">Change or remove a view</h2>
          <xsl:apply-templates select="view:view-rule" mode="edit"/>
        </xsl:if>
        <xsl:apply-templates select="view:views-add"/>
      </xsl:if>
    </section>
  </xsl:template>

  <xsl:template match="view:views-status">
    <h2 id="views-status-title">Status</h2>
    <dl class="meta" aria-labelledby="views-status-title">
      <dt>In force</dt>
      <dd><xsl:value-of select="@in-force"/><xsl:if test="@when"><xsl:text>, bound </xsl:text><xsl:value-of select="@when"/></xsl:if></dd>
      <dt>Last refusal</dt>
      <dd><xsl:value-of select="@refusal"/><xsl:if test="@refused-at"><xsl:text> (at </xsl:text><code class="iri"><xsl:value-of select="@refused-at"/></code>)</xsl:if></dd>
      <dt>Stored</dt>
      <dd><xsl:value-of select="@stored"/></dd>
    </dl>
  </xsl:template>

  <xsl:template match="view:view-rule">
    <tr>
      <th scope="row" class="iri">
        <xsl:choose>
          <xsl:when test="@href"><a><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:value-of select="@name"/></a></xsl:when>
          <xsl:otherwise><xsl:value-of select="@name"/></xsl:otherwise>
        </xsl:choose>
      </th>
      <td><xsl:value-of select="@kind"/><xsl:if test="@editable = 'false'"><p class="note">Change this view over the socket.</p></xsl:if></td>
      <td class="iri"><xsl:value-of select="@target"/><xsl:if test="view:view-filter"><dl><xsl:apply-templates select="view:view-filter" mode="read"/></dl></xsl:if></td>
      <td><xsl:value-of select="@at"/></td>
    </tr>
  </xsl:template>

  <!-- One view's form. Its legend names the view, and both buttons are described by it
       (aria-describedby), so a list of buttons read alone still says which view each is for.
       Enter in a field presses the first button, Save. -->
  <xsl:template match="view:view-rule" mode="edit">
    <xsl:if test="@editable = 'true'">
    <form data-ui-write="" class="panel view-form" method="post">
      <xsl:attribute name="action"><xsl:value-of select="@action"/></xsl:attribute>
      <fieldset>
        <legend><xsl:attribute name="id">view-<xsl:value-of select="@index"/></xsl:attribute><xsl:value-of select="@name"/></legend>
        <input type="hidden" name="base"><xsl:attribute name="value"><xsl:value-of select="@base"/></xsl:attribute></input>
        <input type="hidden" name="was"><xsl:attribute name="value"><xsl:value-of select="@name"/></xsl:attribute></input>
        <input type="hidden" name="was-kind"><xsl:attribute name="value"><xsl:value-of select="@kind"/></xsl:attribute></input>
        <div class="grid">
          <label>Name, after urn:iki:gonk:view:
            <input type="text" name="name" required="required" autocomplete="off" spellcheck="false"><xsl:attribute name="value"><xsl:value-of select="@local"/></xsl:attribute></input>
          </label>
          <label>Target
            <input type="text" name="target" required="required" autocomplete="off" spellcheck="false"><xsl:attribute name="value"><xsl:value-of select="@target"/></xsl:attribute></input>
          </label>
        </div>
        <xsl:if test="view:view-filter"><input type="hidden" name="kind" value="exact"/></xsl:if>
        <xsl:if test="not(view:view-filter)">
        <fieldset class="row kind">
          <legend>Kind</legend>
          <label><input type="radio" name="kind" value="exact"><xsl:if test="@kind = 'exact'"><xsl:attribute name="checked">checked</xsl:attribute></xsl:if></input> Exact: this one name</label>
          <label><input type="radio" name="kind" value="prefix"><xsl:if test="@kind = 'prefix'"><xsl:attribute name="checked">checked</xsl:attribute></xsl:if></input> Prefix: every name that starts with it</label>
        </fieldset>
        </xsl:if>
        <xsl:apply-templates select="view:view-filter" mode="edit"/>
        <p class="row">
          <button type="submit" name="op" value="change"><xsl:attribute name="aria-describedby">view-<xsl:value-of select="@index"/></xsl:attribute>Save</button>
          <button type="submit" name="op" value="remove" class="quiet"><xsl:attribute name="aria-describedby">view-<xsl:value-of select="@index"/></xsl:attribute>Remove</button>
        </p>
      </fieldset>
    </form>
    </xsl:if>
  </xsl:template>

  <xsl:template match="view:views-add">
    <form data-ui-write="" class="panel view-form" method="post" aria-labelledby="views-add-title">
      <xsl:attribute name="action"><xsl:value-of select="@action"/></xsl:attribute>
      <h2 id="views-add-title">Add a view</h2>
      <input type="hidden" name="op" value="add"/>
      <input type="hidden" name="base"><xsl:attribute name="value"><xsl:value-of select="@base"/></xsl:attribute></input>
      <div class="grid">
        <label>Name, after <xsl:value-of select="@prefix"/>
          <input type="text" name="name" required="required" autocomplete="off" spellcheck="false"/>
        </label>
        <label>Target
          <input type="text" name="target" required="required" autocomplete="off" spellcheck="false"/>
        </label>
      </div>
      <fieldset class="row kind">
        <legend>Kind</legend>
        <label><input type="radio" name="kind" value="exact" checked="checked"/> Exact: this one name</label>
        <label><input type="radio" name="kind" value="prefix"/> Prefix: every name that starts with it</label>
      </fieldset>
      <p class="row"><button type="submit">Add view</button></p>
    </form>
  </xsl:template>

  <xsl:template match="view:view-filter" mode="read">
    <dt><xsl:value-of select="@name"/></dt><dd><xsl:value-of select="@value"/></dd>
  </xsl:template>
  <xsl:template match="view:view-filter" mode="edit">
    <label><xsl:value-of select="@name"/>
      <input type="text"><xsl:attribute name="name">filter-<xsl:value-of select="@name"/></xsl:attribute><xsl:attribute name="value"><xsl:value-of select="@value"/></xsl:attribute></input>
    </label>
  </xsl:template>
  <xsl:template match="view:project-views">
    <section class="panel project-views">
      <h2>Saved views for project <xsl:value-of select="@project"/></h2>
      <xsl:choose>
        <xsl:when test="@empty = 'true'"><p>No saved views name this project.</p></xsl:when>
        <xsl:otherwise><ul><xsl:apply-templates select="view:saved-view"/></ul></xsl:otherwise>
      </xsl:choose>
    </section>
  </xsl:template>
  <xsl:template match="view:saved-view">
    <li><a><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:value-of select="@name"/></a></li>
  </xsl:template>
  <xsl:template match="view:save-filter">
    <details class="panel save-filter">
      <summary>Save this filter</summary>
      <form data-ui-write="" method="post" aria-label="Save this filter">
        <xsl:attribute name="action"><xsl:value-of select="@action"/></xsl:attribute>
        <input type="hidden" name="op" value="save-filter"/>
        <input type="hidden" name="base"><xsl:attribute name="value"><xsl:value-of select="@base"/></xsl:attribute></input>
        <input type="hidden" name="ledger"><xsl:attribute name="value"><xsl:value-of select="@ledger"/></xsl:attribute></input>
        <xsl:apply-templates select="view:filter-input"/>
        <label for="saved-filter-name">View name</label>
        <input id="saved-filter-name" name="name" type="text" required="required" aria-describedby="saved-filter-help"/>
        <p id="saved-filter-help" class="note">Use a short name of lowercase letters, digits, hyphens or underscores, starting and ending with a letter or digit. The saved view uses each viewer's own grant.</p>
        <button type="submit">Save filter</button>
      </form>
    </details>
  </xsl:template>
  <xsl:template match="view:filter-input">
    <input type="hidden"><xsl:attribute name="name"><xsl:value-of select="@name"/></xsl:attribute><xsl:attribute name="value"><xsl:value-of select="@value"/></xsl:attribute></input>
  </xsl:template>

  <!-- ======================================================== browse shell -->

  <!--
    The region ikigai-browse's own HTML faces render into. Everything after the first
    paint is THEIR markup and THEIR affordances (hx-get/hx-post at the /k/ adapter), so
    there is nothing here to keep in step with them — which is the point.
  -->
  <!--
    The roots this caller may browse. One link each, into that root's tree; the rest of
    the browse family is reached from there. ⚠ A root the caller cannot read is not in
    this list at all — the page is built from `k::readable_roots`, not from the config.
  -->
  <!-- /l (ledger #1888, src/web.rs::LedgersIndex): every ledger the caller may read, in the
       header menu's order, with the counts the ledger itself answers. A count the caller may
       not read says so in words rather than showing a number it does not have. -->
  <xsl:template name="ledgers">
    <section id="ledgers-index" class="panel ledgers-index" aria-labelledby="ledgers-title">
      <xsl:attribute name="data-rev-src">/rev/ledgers</xsl:attribute>
      <xsl:attribute name="data-rev-at"><xsl:value-of select="@rev-at"/></xsl:attribute>
      <h1 id="ledgers-title"><xsl:value-of select="@title"/></h1>
      <p class="note"><xsl:value-of select="@count"/></p>
      <div class="table-wrap">
        <table class="ledger-table">
          <thead>
            <tr><th scope="col">Ledger</th><th scope="col">Open</th><th scope="col">Total</th></tr>
          </thead>
          <tbody>
            <xsl:apply-templates select="view:ledger-row"/>
          </tbody>
        </table>
      </div>
    </section>
  </xsl:template>

  <!-- /dashboard (ledger #2542, src/dashboard.rs). Two tabs (ledger #2971), each its own page: with
       no script they are plain links with aria-current, and web/gonk.js gives them the ARIA tabs
       pattern, whose keys only a script can honor. The shown panel's slot holds its heading, its
       charts or agent panels (ledger #2820), and the other panel is empty and hidden. -->
  <xsl:template name="dashboard">
    <h1><xsl:value-of select="@heading"/></h1>
    <!-- Ledger #2967, WCAG 2.2.2. web/gonk.js shows the control and rewrites the sentence: with no
         script nothing polls, so the sentence as drawn is true and there is nothing to pause. -->
    <p class="dashboard-live-control">
      <button type="button" id="dashboard-pause" hidden="hidden">Pause updates</button>
      <span id="dashboard-live-state">
        <xsl:attribute name="data-running"><xsl:value-of select="@live-running"/></xsl:attribute>These numbers are as of when this page loaded.</span>
    </p>
    <div class="dashboard-tabs" id="dashboard-tabs">
      <xsl:apply-templates select="view:dashboard-tab"/>
    </div>
    <xsl:apply-templates select="view:dashboard-panel"/>
  </xsl:template>

  <xsl:template match="view:dashboard-tab">
    <a class="dashboard-tab">
      <xsl:attribute name="id">dashboard-tab-<xsl:value-of select="@name"/></xsl:attribute>
      <xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute>
      <xsl:attribute name="data-panel">dashboard-panel-<xsl:value-of select="@name"/></xsl:attribute>
      <xsl:attribute name="data-panel-href"><xsl:value-of select="@panel-href"/></xsl:attribute>
      <xsl:attribute name="data-title">Dashboard: <xsl:value-of select="@label"/> · gonk</xsl:attribute>
      <xsl:if test="@current = 'true'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if>
      <!-- Ledger #4731: this tab's asks carry the proof of possession web/gonk.js signs. -->
      <xsl:if test="@proof = 'true'"><xsl:attribute name="data-proof"></xsl:attribute></xsl:if>
      <xsl:value-of select="@label"/>
    </a>
  </xsl:template>

  <xsl:template match="view:dashboard-panel">
    <section class="dashboard-section">
      <xsl:if test="@rev-at">
        <xsl:attribute name="data-rev-src">/rev/stalled</xsl:attribute>
        <xsl:attribute name="data-rev-at"><xsl:value-of select="@rev-at"/></xsl:attribute>
      </xsl:if>
      <xsl:attribute name="id">dashboard-panel-<xsl:value-of select="@name"/></xsl:attribute>
      <xsl:attribute name="aria-labelledby">dashboard-tab-<xsl:value-of select="@name"/></xsl:attribute>
      <xsl:if test="@current != 'true'"><xsl:attribute name="hidden">hidden</xsl:attribute></xsl:if>
      <xsl:if test="@proof = 'true'"><xsl:attribute name="data-proof"></xsl:attribute></xsl:if>
      <xsl:apply-templates select="view:slot"/>
    </section>
  </xsl:template>

  <!-- One ledger's agents (src/agents.rs): a row per agent, a column per stored question, and a
       <tfoot> row of the totals, "All agents". The <tbody> and <tfoot> arrive through the slot,
       written there because each row is mostly a long link (a transform is quadratic in its nodes). The table scrolls inside its own frame at phone width, reached by
       the links in it. -->
  <xsl:template match="view:agent-panel">
    <section class="panel agent-panel">
      <xsl:attribute name="aria-labelledby"><xsl:value-of select="@id"/>-title</xsl:attribute>
      <h3>
        <xsl:attribute name="id"><xsl:value-of select="@id"/>-title</xsl:attribute>
        <a><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:value-of select="@title"/></a>
      </h3>
      <xsl:choose>
        <xsl:when test="@note"><p class="note"><xsl:value-of select="@note"/></p></xsl:when>
        <xsl:otherwise>
          <xsl:if test="@aliases"><p class="note"><xsl:value-of select="@aliases"/></p></xsl:if>
          <!-- Ledger #3678: the idle holders folded into the totals, and a deadline that passed. -->
          <xsl:if test="@older"><p class="note"><xsl:value-of select="@older"/></p></xsl:if>
          <xsl:if test="@unfinished"><p class="note"><xsl:value-of select="@unfinished"/></p></xsl:if>
          <div class="table-wrap">
            <table class="agent-table">
              <caption class="sr-only">The agents of <xsl:value-of select="@title"/>, one row each</caption>
              <thead>
                <tr>
                  <th scope="col">Agent</th>
                  <xsl:apply-templates select="view:agent-column"/>
                </tr>
              </thead>
              <xsl:apply-templates select="view:slot[@name = 'rows']"/>
            </table>
          </div>
        </xsl:otherwise>
      </xsl:choose>
    </section>
  </xsl:template>

  <xsl:template match="view:agent-column">
    <th scope="col"><xsl:value-of select="."/></th>
  </xsl:template>

  <!-- A ledger's counts over time (src/dashboard.rs computes every number and sentence here).
       The sentence is the text alternative and is on the page for everyone; the svg points at
       it, and the same numbers are in the table behind the disclosure, whose rows
       src/dashboard.rs::table_rows writes (a transform is quadratic in its nodes). y is CSS px and x is a
       percentage of the plot, the lines stretched over their own viewBox, so the text keeps its
       size at any width: labels overflow the plot into .chart-plot's padding. -->
  <xsl:template match="view:chart">
    <figure class="panel chart">
      <xsl:attribute name="aria-labelledby"><xsl:value-of select="@id"/>-title</xsl:attribute>
      <figcaption>
        <xsl:choose>
          <xsl:when test="@href">
            <h3>
              <xsl:attribute name="id"><xsl:value-of select="@id"/>-title</xsl:attribute>
              <a><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:value-of select="@title"/></a>
            </h3>
          </xsl:when>
          <xsl:otherwise>
            <h2>
              <xsl:attribute name="id"><xsl:value-of select="@id"/>-title</xsl:attribute>
              <xsl:value-of select="@title"/>
            </h2>
          </xsl:otherwise>
        </xsl:choose>
        <p class="note">
          <xsl:attribute name="id"><xsl:value-of select="@id"/>-summary</xsl:attribute>
          <xsl:value-of select="@summary"/>
        </p>
      </figcaption>
      <xsl:if test="@drawn = 'true'">
        <div class="chart-plot">
          <svg role="img" width="100%">
            <xsl:attribute name="height"><xsl:value-of select="@height"/></xsl:attribute>
            <xsl:attribute name="aria-labelledby"><xsl:value-of select="@id"/>-summary</xsl:attribute>
            <text x="0" y="10" dx="-6" text-anchor="end">Items</text>
            <xsl:apply-templates select="view:y-tick"/>
            <svg width="100%" preserveAspectRatio="none">
              <xsl:attribute name="height"><xsl:value-of select="@height"/></xsl:attribute>
              <xsl:attribute name="viewBox"><xsl:value-of select="@view-box"/></xsl:attribute>
              <xsl:apply-templates select="view:series" mode="line"/>
            </svg>
            <xsl:apply-templates select="view:series" mode="end"/>
            <xsl:apply-templates select="view:x-tick"/>
            <text x="50%" y="172" text-anchor="middle">Date (UTC)</text>
          </svg>
        </div>
        <details class="chart-data">
          <summary><xsl:value-of select="@table-label"/></summary>
          <div class="table-wrap">
            <table>
              <caption>The first day, the last, and each day a count changed, newest first; a count holds between the rows.</caption>
              <thead>
                <tr>
                  <th scope="col">Date (UTC)</th>
                  <xsl:if test="@shows-open = 'true'"><th scope="col">Open</th></xsl:if>
                  <xsl:if test="@shows-closed = 'true'"><th scope="col">Closed</th></xsl:if>
                </tr>
              </thead>
              <tbody>
                <xsl:apply-templates select="view:slot[@name = 'rows']"/>
              </tbody>
            </table>
          </div>
        </details>
      </xsl:if>
    </figure>
  </xsl:template>

  <xsl:template match="view:y-tick">
    <line x1="0" x2="100%">
      <xsl:attribute name="class"><xsl:value-of select="@class"/></xsl:attribute>
      <xsl:attribute name="y1"><xsl:value-of select="@y"/></xsl:attribute>
      <xsl:attribute name="y2"><xsl:value-of select="@y"/></xsl:attribute>
    </line>
    <text x="0" dx="-6" text-anchor="end">
      <xsl:attribute name="y"><xsl:value-of select="@label-y"/></xsl:attribute>
      <xsl:value-of select="@label"/>
    </text>
  </xsl:template>

  <xsl:template match="view:x-tick">
    <text y="156">
      <xsl:attribute name="x"><xsl:value-of select="@x"/></xsl:attribute>
      <xsl:attribute name="text-anchor"><xsl:value-of select="@anchor"/></xsl:attribute>
      <xsl:value-of select="@label"/>
    </text>
  </xsl:template>

  <xsl:template match="view:series" mode="line">
    <polyline>
      <xsl:attribute name="class">chart-line <xsl:value-of select="@class"/></xsl:attribute>
      <xsl:attribute name="points"><xsl:value-of select="@points"/></xsl:attribute>
    </polyline>
  </xsl:template>

  <xsl:template match="view:series" mode="end">
    <circle cx="100%" r="3">
      <xsl:attribute name="class">chart-dot <xsl:value-of select="@class"/></xsl:attribute>
      <xsl:attribute name="cy"><xsl:value-of select="@end-y"/></xsl:attribute>
    </circle>
    <text class="chart-end" x="100%" dx="8">
      <xsl:attribute name="y"><xsl:value-of select="@label-y"/></xsl:attribute>
      <xsl:value-of select="@label"/>
    </text>
  </xsl:template>

  <xsl:template match="view:ledger-row">
    <tr>
      <th scope="row">
        <a><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:value-of select="@name"/></a>
      </th>
      <td class="num">
        <xsl:choose>
          <xsl:when test="@open"><xsl:value-of select="@open"/></xsl:when>
          <xsl:otherwise>not counted</xsl:otherwise>
        </xsl:choose>
      </td>
      <td class="num">
        <xsl:choose>
          <xsl:when test="@total"><xsl:value-of select="@total"/></xsl:when>
          <xsl:otherwise>not counted</xsl:otherwise>
        </xsl:choose>
      </td>
    </tr>
  </xsl:template>

  <!-- A repository's harness (ledger #3721, src/harness.rs): the intro, a sign-in for a caller
       whose grant reads no repository, and the body src/harness.rs draws into the slot. -->
  <xsl:template name="harness">
    <section id="harness" class="panel harness" aria-labelledby="harness-title">
      <xsl:attribute name="data-rev-src"><xsl:value-of select="@rev-src"/></xsl:attribute>
      <xsl:attribute name="data-rev-at"><xsl:value-of select="@rev-at"/></xsl:attribute>
      <h1 id="harness-title"><xsl:value-of select="@title"/></h1>
      <xsl:if test="@message != ''">
        <p class="note"><xsl:value-of select="@message"/></p>
      </xsl:if>
      <xsl:apply-templates select="view:signin"/>
      <xsl:apply-templates select="view:slot"/>
    </section>
  </xsl:template>

  <!-- The inquiry client's views (ledger #3695, src/inquiry.rs): the three views as links (confirmed
       spam since ledger #5306), the
       spam view's day, and the view's body, which ikigai-inquiry draws and src/inquiry.rs
       splices into the slot. Unconfigured, the line to add instead. -->
  <xsl:template name="inquiry">
    <section id="inquiry" class="panel inquiry" aria-labelledby="inquiry-title">
      <xsl:attribute name="data-rev-src">/rev/inquiry</xsl:attribute>
      <xsl:attribute name="data-rev-at"><xsl:value-of select="@rev-at"/></xsl:attribute>
      <h1 id="inquiry-title"><xsl:value-of select="@title"/></h1>
      <xsl:if test="@message">
        <p class="note"><xsl:value-of select="@message"/></p>
      </xsl:if>
      <xsl:if test="@config">
        <pre><code><xsl:value-of select="@config"/></code></pre>
      </xsl:if>
      <xsl:if test="not(@config)">
        <nav class="inquiry-views" aria-label="Inquiry views">
          <ul>
            <li><a><xsl:attribute name="href"><xsl:value-of select="@pending-href"/></xsl:attribute><xsl:if test="@inquiry-view = 'pending'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if>Pending</a></li>
            <li><a><xsl:attribute name="href"><xsl:value-of select="@spam-href"/></xsl:attribute><xsl:if test="@inquiry-view = 'spam'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if>Spam</a></li>
            <li><a><xsl:attribute name="href"><xsl:value-of select="@confirmed-href"/></xsl:attribute><xsl:if test="@inquiry-view = 'confirmed'"><xsl:attribute name="aria-current">page</xsl:attribute></xsl:if>Confirmed spam</a></li>
          </ul>
        </nav>
        <xsl:if test="@inquiry-view = 'spam'">
          <form method="get" class="row wrap">
            <xsl:attribute name="action"><xsl:value-of select="@spam-href"/></xsl:attribute>
            <label for="inquiry-day">Day</label>
            <input id="inquiry-day" name="day" type="date">
              <xsl:if test="@day"><xsl:attribute name="value"><xsl:value-of select="@day"/></xsl:attribute></xsl:if>
            </input>
            <button type="submit">Show this day</button>
          </form>
        </xsl:if>
      </xsl:if>
      <xsl:apply-templates select="view:slot"/>
    </section>
  </xsl:template>

  <xsl:template name="roots">
    <section id="roots" class="panel roots" aria-labelledby="roots-title">
      <xsl:attribute name="data-rev-src">/rev/browse</xsl:attribute>
      <xsl:attribute name="data-rev-at"><xsl:value-of select="@rev-at"/></xsl:attribute>
      <h1 id="roots-title"><xsl:value-of select="@title"/></h1>
      <xsl:if test="@message != ''">
        <p class="note"><xsl:value-of select="@message"/></p>
      </xsl:if>
      <xsl:apply-templates select="view:signin"/>
      <ul class="root-list">
        <xsl:apply-templates select="view:root"/>
      </ul>
    </section>
  </xsl:template>

  <xsl:template match="view:root">
    <li>
      <a class="root-link">
        <xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute>
        <xsl:value-of select="@name"/>
      </a>
      <span class="note"><xsl:value-of select="@iri"/></span>
    </li>
  </xsl:template>

  <xsl:template name="browse">
    <section class="browse-shell" aria-label="Browse">
      <!-- The posture the layout sheet keys on, when the door knows this caller cannot
           write annotations. Unanchored in that sheet, so this ancestor will do. -->
      <xsl:if test="@posture">
        <xsl:attribute name="data-browse-posture"><xsl:value-of select="@posture"/></xsl:attribute>
      </xsl:if>
      <xsl:choose>
        <xsl:when test="@start-url">
          <xsl:call-template name="github"/>
          <div id="browse" class="browse" hx-trigger="load" hx-swap="innerHTML">
            <xsl:attribute name="hx-get"><xsl:value-of select="@start-url"/></xsl:attribute>
            <p class="note"><xsl:value-of select="@message"/></p>
          </div>
          <xsl:apply-templates select="view:file-items"/>
        </xsl:when>
        <xsl:otherwise>
          <div id="browse" class="browse panel">
            <h1><xsl:value-of select="@title"/></h1>
            <xsl:if test="@message">
              <p class="note"><xsl:value-of select="@message"/></p>
            </xsl:if>
            <xsl:apply-templates select="view:signin"/>
          </div>
        </xsl:otherwise>
      </xsl:choose>
    </section>
  </xsl:template>


  <!--
    The open ledger items about the file the browse page opens on (ledger #3667,
    src/file_items.rs): a heading, then a list, findings first by severity, each a link to its
    item with its severity said in words; or a sentence when there are none. Only what the
    caller's grant reads is here. web/gonk.js hides the section when the region moves to
    another view, so it never sits beside another file.
  -->
  <xsl:template match="view:file-items">
    <section id="file-items" class="file-items panel" aria-labelledby="file-items-heading">
      <xsl:attribute name="data-file"><xsl:value-of select="@file"/></xsl:attribute>
      <xsl:attribute name="data-browse-view"><xsl:value-of select="@view"/></xsl:attribute>
      <h2 id="file-items-heading">Ledger items about this file</h2>
      <xsl:choose>
        <xsl:when test="view:file-item">
          <p class="note">Open items in the ledgers you may read, findings first, most severe first.</p>
          <ul class="file-items-list">
            <xsl:for-each select="view:file-item">
              <li>
                <a>
                  <xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute>
                  <span class="file-item-number"><xsl:value-of select="@display"/></span>
                  <xsl:value-of select="' '"/>
                  <xsl:value-of select="."/>
                </a>
                <xsl:if test="@severity">
                  <xsl:value-of select="' '"/>
                  <span class="file-item-severity">(finding, <xsl:value-of select="@severity"/>)</span>
                </xsl:if>
              </li>
            </xsl:for-each>
          </ul>
          <xsl:if test="@more != '0'">
            <p class="note"><xsl:value-of select="@more"/> more open items about this file are not listed.</p>
          </xsl:if>
        </xsl:when>
        <xsl:otherwise>
          <p class="note">No open ledger item you may read is about this file.</p>
        </xsl:otherwise>
      </xsl:choose>
    </section>
  </xsl:template>

  <!--
    "On GitHub" (ledger #1907, src/github.rs): the same directory or file on GitHub, above
    the region. The shell draws it for the view it opens on; web/gonk.js swaps in this same
    template's fragment (urn:iki:gonk:github:…, as=text/html) whenever the region moves to
    another view, and carries a file view's #L10 or #L10-L20 onto the link from data-base.
    Like every link to GitHub here, it opens in a new tab and says so. With no link the paragraph is
    still drawn, hidden, so the script has one place to swap into.
  -->
  <xsl:template name="github">
    <xsl:choose>
      <xsl:when test="view:github"><xsl:apply-templates select="view:github"/></xsl:when>
      <xsl:otherwise><p id="github" class="github" data-ui-quiet="" hidden="hidden"></p></xsl:otherwise>
    </xsl:choose>
  </xsl:template>

  <xsl:template match="view:github">
    <p id="github" class="github" data-ui-quiet="">
      <a class="github-link">
        <xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute>
        <xsl:attribute name="data-base"><xsl:value-of select="@href"/></xsl:attribute>
        <xsl:if test="@kind = 'file'">
          <xsl:attribute name="data-lines">true</xsl:attribute>
        </xsl:if>
        <!-- A new tab, said aloud, for the reasons render::NEW_TAB_ATTRS and NEW_TAB_NOTE give. -->
        <xsl:attribute name="target">_blank</xsl:attribute>
        <xsl:attribute name="rel">noopener noreferrer</xsl:attribute>
        <xsl:text>On GitHub</xsl:text>
        <span class="sr-only"> (opens in a new tab)</span>
      </a>
      <xsl:if test="@note">
        <span class="note github-note"><xsl:value-of select="@note"/></span>
      </xsl:if>
    </p>
  </xsl:template>

  <!-- ==================================================== the review queue -->

  <!--
    Ledger #444. The rows come from `urn:repo:{root}:findings` in the order that resource
    returns them (triage order: severity rank, then path, then position) and are NOT
    re-sorted here. The severity menu, the decision buttons and this state nav are all
    rendered from `view:*` elements the Rust side built out of the resources' own
    `one_of` declarations — there is no severity word, decision word or state word written
    anywhere in this stylesheet, and that is deliberate (src/queue.rs).
  -->
  <xsl:template name="queue">
    <section id="queue" class="queue">
      <!-- ★ The one page in gonk whose content changes with nobody touching it, and until
           ledger #469 the one page that never refreshed itself.

           It has NO clock of its own. `@news` is the event the header badge's existing poll
           raises when the queue's revision changes (web/gonk.js relays it), so this list is
           re-fetched when there is something to show and never on a timer — one cadence on
           this server, and it is src/queue.rs::BADGE_EVERY. `@refresh-url` keeps the filter
           AND the row bound the human is looking at. -->
      <xsl:if test="@refresh-url">
        <xsl:attribute name="hx-get"><xsl:value-of select="@refresh-url"/></xsl:attribute>
        <xsl:attribute name="hx-trigger"><xsl:value-of select="@news"/></xsl:attribute>
        <xsl:attribute name="hx-target">#queue</xsl:attribute>
        <xsl:attribute name="data-ui-quiet"></xsl:attribute>
        <xsl:attribute name="hx-swap">outerHTML</xsl:attribute>
      </xsl:if>
      <header class="queue-head">
        <h1><xsl:value-of select="@title"/></h1>
        <p class="note"><xsl:value-of select="@message"/></p>
        <nav class="filters" aria-label="Pipeline state">
          <xsl:apply-templates select="view:state"/>
        </nav>
        <!-- The scope (ledger #496): the serious set the page asks about, or everything. The
             serious words in the label are the CONFIGURATION's, passed through from Rust —
             this file still spells no severity. -->
        <xsl:if test="view:scope">
          <nav class="filters scope" aria-label="Severity">
            <xsl:apply-templates select="view:scope"/>
          </nav>
        </xsl:if>
        <!-- The batch view (ledger #506): one entry per group kind, the words the findings
             contract's own `group` set declares, in its order — this file spells none. -->
        <xsl:if test="view:kind">
          <nav class="filters kinds" aria-label="Decide in batches">
            <span class="filters-label">decide in batches:</span>
            <xsl:apply-templates select="view:kind"/>
          </nav>
        </xsl:if>
        <!-- The walk (ledger #653): the unconfirmed declines that still steer, offered when
             the findings contract declares it. -->
        <xsl:if test="view:walk">
          <nav class="filters walk" aria-label="Revisit declines">
            <span class="filters-label">revisit:</span>
            <xsl:apply-templates select="view:walk"/>
          </nav>
        </xsl:if>
      </header>
      <xsl:apply-templates select="view:intray"/>
      <xsl:apply-templates select="view:backfill"/>
      <xsl:apply-templates select="view:flash"/>
      <!-- ★ The same sentence, ANNOUNCED (ledger #657): a swapped-in paragraph is seen and
           not heard, so a fragment also carries it out of band into #status, the polite live
           region every page already has. `innerHTML` keeps that region the element the
           screen reader is already watching. The wrapper is hidden so that, with scripting
           off and nothing to move it, the sentence is not shown twice. -->
      <xsl:if test="view:flash and @full = 'false'">
        <div id="status" hx-swap-oob="innerHTML" hidden="hidden">
          <xsl:apply-templates select="view:flash" mode="announce"/>
        </div>
      </xsl:if>
      <xsl:if test="@posture-text">
        <p class="note posture"><xsl:value-of select="@posture-text"/></p>
      </xsl:if>
      <xsl:apply-templates select="view:denied"/>
      <xsl:apply-templates select="view:hidden"/>
      <xsl:apply-templates select="view:order"/>
      <xsl:apply-templates select="view:folded"/>
      <xsl:apply-templates select="view:signin"/>
      <xsl:if test="@empty = 'true'">
        <p class="empty"><xsl:value-of select="@empty-text"/></p>
      </xsl:if>
      <xsl:if test="@count-text">
        <p class="count">
          <span class="how-many"><xsl:value-of select="@count-text"/></span>
          <xsl:if test="@more = 'true'">
            <a class="more" hx-target="#queue" hx-swap="outerHTML">
              <xsl:attribute name="href"><xsl:value-of select="@more-url"/></xsl:attribute>
              <xsl:attribute name="hx-get"><xsl:value-of select="@more-rows-url"/></xsl:attribute>
              <xsl:attribute name="hx-push-url"><xsl:value-of select="@more-url"/></xsl:attribute>
              <xsl:value-of select="@more-label"/>
            </a>
          </xsl:if>
        </p>
      </xsl:if>
      <!-- ⚠ A refresh that was HELD BACK, because a human had a decision open on this list
           (web/gonk.js decides; the sentence is the server's). Hidden until that happens,
           and web/gonk.js says it in #status, so it is announced rather than only seen. -->
      <xsl:if test="@stale-text">
        <p class="stale" id="queue-stale" hidden="hidden"><xsl:value-of select="@stale-text"/></p>
      </xsl:if>
      <ol class="findings">
        <xsl:apply-templates select="view:finding"/>
        <xsl:apply-templates select="view:slot[@name = 'rows']"/>
      </ol>
      <xsl:apply-templates select="view:no-form"/>
      <xsl:apply-templates select="view:batch"/>
      <xsl:apply-templates select="view:slot[@name = 'batches']"/>
      <xsl:apply-templates select="view:slot[@name = 'walk']"/>
    </section>
  </xsl:template>

  <xsl:template match="view:walk">
    <a hx-target="#queue" hx-swap="outerHTML">
      <xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute>
      <xsl:attribute name="hx-get"><xsl:value-of select="@rows-url"/></xsl:attribute>
      <xsl:attribute name="hx-push-url"><xsl:value-of select="@href"/></xsl:attribute>
      <xsl:if test="@current = 'true'"><xsl:attribute name="aria-current">true</xsl:attribute></xsl:if>
      <xsl:value-of select="@label"/>
    </a>
  </xsl:template>

  <!-- ★ The walk (ledger #653): one burst or batch of unconfirmed declines, oldest first. The
       grouping, the order and which declines are here are ikigai-browse's answer
       (`summary=unconfirmed`); src/walk.rs only joins one burst seen from two roots. -->
  <xsl:template match="view:walk-group">
    <section class="group walk-group">
      <h2 class="group-label"><xsl:value-of select="@label"/></h2>
      <p class="note"><xsl:value-of select="@count-text"/></p>
      <ol class="findings">
        <xsl:apply-templates select="view:decline"/>
      </ol>
    </section>
  </xsl:template>

  <!-- One unconfirmed decline: the finding, the decision on record (which says it is
       unconfirmed, in words), what it still marks, and the revise forms. -->
  <xsl:template match="view:decline">
    <li class="finding declined">
      <xsl:attribute name="id">decline-<xsl:value-of select="@id"/></xsl:attribute>
      <div class="finding-head">
        <span>
          <xsl:attribute name="class">badge sev <xsl:value-of select="@severity"/></xsl:attribute>
          <xsl:value-of select="@severity-label"/>
        </span>
        <xsl:choose>
          <xsl:when test="@browse-href">
            <a class="finding-where">
              <xsl:attribute name="href"><xsl:value-of select="@browse-href"/></xsl:attribute>
              <xsl:value-of select="@repo"/><xsl:text>/</xsl:text><xsl:value-of select="@where"/>
            </a>
          </xsl:when>
          <xsl:otherwise>
            <span class="finding-where"><xsl:value-of select="@repo"/><xsl:text>/</xsl:text><xsl:value-of select="@where"/></span>
          </xsl:otherwise>
        </xsl:choose>
        <a class="finding-link">
          <xsl:attribute name="href"><xsl:value-of select="@finding-href"/></xsl:attribute>
          <xsl:text>the finding</xsl:text>
        </a>
      </div>
      <p class="finding-body" data-linkify="default"><xsl:value-of select="view:body"/></p>
      <xsl:if test="view:quote">
        <pre class="finding-quote"><xsl:value-of select="view:quote"/></pre>
      </xsl:if>
      <p class="note finding-prov"><xsl:value-of select="@provenance"/></p>
      <xsl:apply-templates select="view:decision"/>
      <xsl:apply-templates select="view:steers"/>
      <xsl:apply-templates select="view:revise"/>
    </li>
  </xsl:template>

  <xsl:template match="view:steers">
    <p class="note steers">
      <xsl:value-of select="@label"/>
      <xsl:for-each select="view:pending">
        <xsl:value-of select="' '"/>
        <a class="finding-link"><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:value-of select="."/></a>
      </xsl:for-each>
    </p>
  </xsl:template>

  <!-- ★ Revising a decline: TWO forms, because the Sink refuses a rating beside a withdrawal
       and a severity menu always submits a value. The first carries the answers (confirm,
       reverse) with a rating, a word and a note; the second the revision-only words with a
       note. Both name the decision they revise (`revises`) and post to the Queue's own
       adapter, which stamps `made=single`; `_summary` keeps the re-render on the walk. The
       words and their order arrive from src/walk.rs, which reads them from the contract. -->
  <xsl:template match="view:revise">
    <xsl:if test="@problem">
      <p class="problem">
        <xsl:attribute name="id">problem-<xsl:value-of select="@id"/></xsl:attribute>
        <xsl:value-of select="@problem"/>
      </p>
    </xsl:if>
    <form data-ui-write="" class="decide revise" method="post" hx-target="#queue" hx-swap="outerHTML">
      <xsl:attribute name="action"><xsl:value-of select="@action"/></xsl:attribute>
      <xsl:attribute name="hx-post"><xsl:value-of select="@action"/></xsl:attribute>
      <xsl:if test="@refused = 'true'"><xsl:attribute name="data-refused">true</xsl:attribute></xsl:if>
      <xsl:call-template name="revise-hidden"/>
      <label class="decide-severity">
        <xsl:text>Severity</xsl:text>
        <select name="severity">
          <xsl:if test="@required = 'true'"><xsl:attribute name="required">required</xsl:attribute></xsl:if>
          <xsl:if test="@problem">
            <xsl:attribute name="autofocus">autofocus</xsl:attribute>
            <xsl:attribute name="aria-describedby">problem-<xsl:value-of select="@id"/></xsl:attribute>
          </xsl:if>
          <xsl:apply-templates select="view:severity-option"/>
        </select>
      </label>
      <xsl:if test="view:reason-option">
        <label class="decide-severity">
          <xsl:text>Reason word</xsl:text>
          <select name="reason">
            <xsl:apply-templates select="view:reason-option"/>
          </select>
        </label>
      </xsl:if>
      <label class="decide-reason">
        <xsl:text>Note — kept with the revision</xsl:text>
        <textarea name="content" rows="2"><xsl:value-of select="view:note"/></textarea>
      </label>
      <div class="decide-buttons">
        <xsl:for-each select="view:answer-option">
          <button type="submit" name="decision">
            <xsl:attribute name="value"><xsl:value-of select="@value"/></xsl:attribute>
            <xsl:attribute name="class">decide-button <xsl:value-of select="@value"/></xsl:attribute>
            <xsl:value-of select="@label"/>
          </button>
        </xsl:for-each>
      </div>
    </form>
    <xsl:if test="view:withdraw-option">
      <form data-ui-write="" class="decide withdraw" method="post" hx-target="#queue" hx-swap="outerHTML">
        <xsl:attribute name="action"><xsl:value-of select="@action"/></xsl:attribute>
        <xsl:attribute name="hx-post"><xsl:value-of select="@action"/></xsl:attribute>
        <xsl:call-template name="revise-hidden"/>
        <p class="note"><xsl:value-of select="@withdraw-text"/></p>
        <label class="decide-reason">
          <xsl:text>Note — why withdraw it (optional)</xsl:text>
          <textarea name="content" rows="1"></textarea>
        </label>
        <div class="decide-buttons">
          <xsl:for-each select="view:withdraw-option">
            <button type="submit" name="decision">
              <xsl:attribute name="value"><xsl:value-of select="@value"/></xsl:attribute>
              <xsl:attribute name="class">decide-button <xsl:value-of select="@value"/></xsl:attribute>
              <xsl:value-of select="@label"/>
            </button>
          </xsl:for-each>
        </div>
      </form>
    </xsl:if>
  </xsl:template>

  <!-- ★ The verdict filter's mode, carried through a decision's re-render (ledger #704). The
       field's NAME arrives from src/verdict.rs (`@shown-field`), so this file spells no
       verdict word; an empty value means the default. -->
  <xsl:template name="shown-field">
    <xsl:if test="@shown-field">
      <input type="hidden">
        <xsl:attribute name="name"><xsl:value-of select="@shown-field"/></xsl:attribute>
        <xsl:attribute name="value"><xsl:value-of select="@shown-value"/></xsl:attribute>
      </input>
    </xsl:if>
  </xsl:template>

  <xsl:template name="revise-hidden">
    <input type="hidden" name="id"><xsl:attribute name="value"><xsl:value-of select="@id"/></xsl:attribute></input>
    <input type="hidden" name="revises"><xsl:attribute name="value"><xsl:value-of select="@revises"/></xsl:attribute></input>
    <input type="hidden" name="_repo"><xsl:attribute name="value"><xsl:value-of select="@repo"/></xsl:attribute></input>
    <input type="hidden" name="_summary"><xsl:attribute name="value"><xsl:value-of select="@summary"/></xsl:attribute></input>
  </xsl:template>

  <xsl:template match="view:kind">
    <a hx-target="#queue" hx-swap="outerHTML">
      <xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute>
      <xsl:attribute name="hx-get"><xsl:value-of select="@rows-url"/></xsl:attribute>
      <xsl:attribute name="hx-push-url"><xsl:value-of select="@href"/></xsl:attribute>
      <xsl:if test="@current = 'true'"><xsl:attribute name="aria-current">true</xsl:attribute></xsl:if>
      <xsl:value-of select="@name"/>
    </a>
  </xsl:template>

  <!-- A group that repeated a later kind's proposal, said rather than silently dropped. -->
  <xsl:template match="view:folded">
    <p class="note folded"><xsl:value-of select="."/></p>
  </xsl:template>

  <!-- ★ One batch: a form over one proposed group — or, in the twin-carrying view, over every
       group at once, each member with its own twin's word. The members are SHOWN and each
       carries its own box; nothing is decided until the button, and only ticked boxes are
       sent. ⚠ There is no publish here, and no decision field at all: the adapter declines,
       and refuses any other decision by name. -->
  <!-- ★ The FORM carries the htmx post (ledger #657), not the button: htmx validates only a
       request whose element is a form, so a post on the button skipped every `required`
       here, and the browser's own check — which names the control and focuses it — never
       ran. `_key` says which form this was, so a refusal is drawn back into this one, and
       `data-refused` marks a form drawn back that way: it is a decision in progress, which
       web/gonk.js will not let a news refresh replace. -->
  <xsl:template match="view:batch">
    <form data-ui-write="" class="batch" method="post" hx-target="#queue" hx-swap="outerHTML">
      <xsl:attribute name="action"><xsl:value-of select="@action"/></xsl:attribute>
      <xsl:attribute name="hx-post"><xsl:value-of select="@action"/></xsl:attribute>
      <xsl:attribute name="data-key"><xsl:value-of select="@key"/></xsl:attribute>
      <xsl:if test="@refused = 'true'"><xsl:attribute name="data-refused">true</xsl:attribute></xsl:if>
      <input type="hidden" name="_key"><xsl:attribute name="value"><xsl:value-of select="@key"/></xsl:attribute></input>
      <input type="hidden" name="_group"><xsl:attribute name="value"><xsl:value-of select="@group"/></xsl:attribute></input>
      <input type="hidden" name="_repo"><xsl:attribute name="value"><xsl:value-of select="@repo"/></xsl:attribute></input>
      <input type="hidden" name="_severity"><xsl:attribute name="value"><xsl:value-of select="@scope"/></xsl:attribute></input>
      <xsl:call-template name="shown-field"/>
      <xsl:apply-templates select="view:group"/>
      <xsl:apply-templates select="view:slot[@name = 'groups']"/>
      <xsl:if test="@decide = 'true'">
        <div class="batch-decide">
          <!-- The batch's one word: REQUIRED on a group form, where it is every ticked
               member's reason; OPTIONAL in the twin-carrying form, where it is the fallback
               for a member whose twin had no word (ledger #508) and a member's own picker
               wins. The label, with the count, is the server's. -->
          <xsl:if test="view:reason-option">
            <label class="batch-word">
              <xsl:value-of select="@word-label"/>
              <select name="reason">
                <xsl:if test="@word-required = 'true'"><xsl:attribute name="required">required</xsl:attribute></xsl:if>
                <!-- A refused form whose members take THIS word: the control that fixes
                     them, so it takes the focus and says it is the problem. -->
                <xsl:if test="@word-autofocus = 'true'">
                  <xsl:attribute name="autofocus">autofocus</xsl:attribute>
                  <xsl:attribute name="aria-invalid">true</xsl:attribute>
                </xsl:if>
                <xsl:apply-templates select="view:reason-option"/>
              </select>
            </label>
          </xsl:if>
          <button type="submit">
            <xsl:attribute name="class"><xsl:value-of select="@button-class"/></xsl:attribute>
            <xsl:value-of select="@button-label"/>
          </button>
        </div>
      </xsl:if>
    </form>
  </xsl:template>

  <xsl:template match="view:group">
    <section class="group">
      <h2 class="group-label">
        <xsl:choose>
          <xsl:when test="@browse-href">
            <a><xsl:attribute name="href"><xsl:value-of select="@browse-href"/></xsl:attribute><xsl:value-of select="@label"/></a>
          </xsl:when>
          <xsl:otherwise><xsl:value-of select="@label"/></xsl:otherwise>
        </xsl:choose>
      </h2>
      <!-- A target-only group's suggested word (ledger #508): SHOWN here, never pre-selected
           in the picker below — its members start unticked, and the person ticks what they
           have read. -->
      <xsl:if test="@suggested-label">
        <p class="note suggested-word"><xsl:value-of select="@suggested-label"/></p>
      </xsl:if>
      <!-- The label above is browse's and counts every severity; this is what the serious
           scope left out of THIS group, so the two numbers agree. -->
      <xsl:if test="@left-out">
        <p class="note left-out"><xsl:value-of select="@left-out"/></p>
      </xsl:if>
      <!-- What the verdict filter left out of THIS group (ledger #704), said rather than
           silently subtracted from browse's label. -->
      <xsl:if test="@judged-out">
        <p class="note left-out"><xsl:value-of select="@judged-out"/></p>
      </xsl:if>
      <xsl:apply-templates select="view:twin"/>
      <ol class="findings group-members">
        <xsl:apply-templates select="view:kept"/>
        <xsl:apply-templates select="view:member"/>
      </ol>
    </section>
  </xsl:template>

  <!-- The declined twin's decision line: what a human already said about this claim. -->
  <xsl:template match="view:twin">
    <p class="prior-decision twin">
      <xsl:text>the like claim on this line was </xsl:text><xsl:value-of select="@outcome"/>
      <xsl:if test="@reason"><xsl:text> (</xsl:text><span class="reason-word"><xsl:value-of select="@reason"/></span><xsl:text>)</xsl:text></xsl:if>
      <xsl:text> as </xsl:text><xsl:value-of select="@severity"/>
      <xsl:text> · </xsl:text><xsl:value-of select="@at"/>
      <xsl:if test="view:note"><xsl:text>: </xsl:text><span class="prior-note"><xsl:value-of select="view:note"/></span></xsl:if>
      <xsl:text> · </xsl:text><span class="prior-twin"><xsl:value-of select="@twin-id"/></span>
      <xsl:call-template name="unconfirmed"/>
    </p>
  </xsl:template>

  <!-- ★ An UNCONFIRMED decline (ledger #653), said in words — never by a color alone — with
       the link to the walk where it can be confirmed, withdrawn or reversed. -->
  <xsl:template name="unconfirmed">
    <xsl:if test="@unconfirmed">
      <xsl:text> · </xsl:text>
      <span class="unconfirmed"><xsl:value-of select="@unconfirmed"/></span>
      <xsl:if test="@walk-href">
        <xsl:text> — </xsl:text>
        <a class="walk-link"><xsl:attribute name="href"><xsl:value-of select="@walk-href"/></xsl:attribute><xsl:value-of select="@walk-label"/></a>
      </xsl:if>
    </xsl:if>
  </xsl:template>

  <!-- The row a group proposes to KEEP (the oldest of reworded repeats on one line): shown
       above the members, unticked and locked, so the person sees what survives the batch. -->
  <xsl:template match="view:kept">
    <li class="finding member kept">
      <label class="member-tick">
        <input type="checkbox" disabled="disabled"/>
        <span class="badge final">kept</span>
      </label>
      <xsl:call-template name="member-card"/>
    </li>
  </xsl:template>

  <xsl:template match="view:member">
    <li>
      <xsl:attribute name="class">finding member<xsl:if test="@problem"> offending</xsl:if></xsl:attribute>
      <label class="member-tick">
        <!-- Ticked at first only beside EVIDENCE (a twin or a kept row — ledger #508); a
             box the Sink would refuse (an unrated finding) is locked. Both are the server's
             call: `ticked` and `tickable` arrive on the element. -->
        <input type="checkbox" name="member">
          <xsl:attribute name="value"><xsl:value-of select="@id"/></xsl:attribute>
          <xsl:if test="@ticked = 'true'"><xsl:attribute name="checked">checked</xsl:attribute></xsl:if>
          <xsl:if test="@tickable != 'true'"><xsl:attribute name="disabled">disabled</xsl:attribute></xsl:if>
          <xsl:attribute name="aria-label">include <xsl:value-of select="@where"/> in this batch</xsl:attribute>
        </input>
      </label>
      <!-- The group this member was proposed in, for the door's `batch=` stamp (ledger #653):
           a twin-carrying form holds many groups, so the form's own key cannot say it. -->
      <xsl:if test="@tickable = 'true' and @group-key != ''">
        <input type="hidden">
          <xsl:attribute name="name">key:<xsl:value-of select="@id"/></xsl:attribute>
          <xsl:attribute name="value"><xsl:value-of select="@group-key"/></xsl:attribute>
        </input>
      </xsl:if>
      <xsl:call-template name="member-card"/>
      <!-- ★ Why a member with a twin starts UNTICKED (ledger #653): the decline it repeats is
           unconfirmed, so it is no evidence. Said in words, with the way to revisit it. -->
      <xsl:if test="@unticked-why">
        <p class="note unticked-why">
          <xsl:value-of select="@unticked-why"/>
          <xsl:if test="@walk-href">
            <xsl:value-of select="' '"/>
            <a class="walk-link"><xsl:attribute name="href"><xsl:value-of select="@walk-href"/></xsl:attribute><xsl:value-of select="@walk-label"/></a>
          </xsl:if>
        </p>
      </xsl:if>
      <xsl:if test="@untickable">
        <p class="note warn">
          <xsl:value-of select="@untickable"/>
          <xsl:if test="@untickable-link">
            <xsl:value-of select="' '"/>
            <a class="finding-link"><xsl:attribute name="href"><xsl:value-of select="@finding-href"/></xsl:attribute><xsl:value-of select="@untickable-link"/></a>
          </xsl:if>
        </p>
      </xsl:if>
      <!-- ★ What a refused batch said about THIS finding (ledger #657), in words: the
           mark is text, never color alone, and the picker below points at it. -->
      <xsl:if test="@problem">
        <p class="problem">
          <xsl:attribute name="id">problem-<xsl:value-of select="@id"/></xsl:attribute>
          <xsl:value-of select="@problem"/>
        </p>
      </xsl:if>
      <!-- The member's OWN word, in the twin-carrying view: its twin's, pre-selected. An
           empty first option means the twin had none, and the batch is refused until one is
           picked, a batch word is chosen, or this box is unticked. `data-member` and
           `data-missing` are for web/gonk.js, which makes this picker required exactly while
           its box is ticked with no word behind it; the sentence is the server's. -->
      <xsl:if test="@reason-name">
        <label class="batch-word member-word">
          <xsl:text>Reason</xsl:text>
          <select>
            <xsl:attribute name="name"><xsl:value-of select="@reason-name"/></xsl:attribute>
            <xsl:attribute name="aria-label"><xsl:value-of select="@reason-label"/></xsl:attribute>
            <xsl:attribute name="data-member"><xsl:value-of select="@id"/></xsl:attribute>
            <xsl:attribute name="data-missing"><xsl:value-of select="@reason-missing"/></xsl:attribute>
            <xsl:if test="@problem">
              <xsl:attribute name="aria-invalid">true</xsl:attribute>
              <xsl:attribute name="aria-describedby">problem-<xsl:value-of select="@id"/></xsl:attribute>
            </xsl:if>
            <xsl:if test="@autofocus = 'true'"><xsl:attribute name="autofocus">autofocus</xsl:attribute></xsl:if>
            <xsl:apply-templates select="view:reason-option"/>
          </select>
        </label>
      </xsl:if>
    </li>
  </xsl:template>

  <!-- A member's card — folded, like a row, when the judge refuted it (ledger #696). The tick
       and the member's own picker sit OUTSIDE the fold, so a folded member is decided with the
       rest of the batch exactly as an open one is. -->
  <xsl:template name="member-card">
    <xsl:choose>
      <xsl:when test="@fold = 'true'">
        <details class="verdict-fold">
          <summary>
            <xsl:value-of select="@verdict-label"/><xsl:text> — </xsl:text><xsl:value-of select="@where"/>
            <xsl:text> (folded; open it to read what the judge answered)</xsl:text>
          </summary>
          <xsl:call-template name="member-card-body"/>
        </details>
      </xsl:when>
      <xsl:otherwise><xsl:call-template name="member-card-body"/></xsl:otherwise>
    </xsl:choose>
  </xsl:template>

  <xsl:template name="member-card-body">
    <div class="finding-head">
      <span>
        <xsl:attribute name="class">badge sev <xsl:value-of select="@severity"/></xsl:attribute>
        <xsl:value-of select="@severity-label"/>
      </span>
      <xsl:if test="@orphaned = 'true'"><span class="badge warn">orphaned</span></xsl:if>
      <xsl:choose>
        <xsl:when test="@browse-href">
          <a class="finding-where">
            <xsl:attribute name="href"><xsl:value-of select="@browse-href"/></xsl:attribute>
            <xsl:value-of select="@where"/>
          </a>
        </xsl:when>
        <xsl:otherwise><span class="finding-where"><xsl:value-of select="@where"/></span></xsl:otherwise>
      </xsl:choose>
    </div>
    <p class="finding-body" data-linkify="default"><xsl:value-of select="view:body"/></p>
    <xsl:if test="view:quote">
      <pre class="finding-quote"><xsl:value-of select="view:quote"/></pre>
    </xsl:if>
    <p class="note finding-prov"><xsl:value-of select="@provenance"/></p>
    <xsl:call-template name="verdict-line"/>
    <xsl:apply-templates select="view:prior"/>
  </xsl:template>

  <xsl:template match="view:state">
    <a hx-target="#queue" hx-swap="outerHTML">
      <xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute>
      <xsl:attribute name="hx-get"><xsl:value-of select="@rows-url"/></xsl:attribute>
      <xsl:attribute name="hx-push-url"><xsl:value-of select="@href"/></xsl:attribute>
      <xsl:if test="@current = 'true'"><xsl:attribute name="aria-current">true</xsl:attribute></xsl:if>
      <xsl:value-of select="@name"/>
    </a>
  </xsl:template>

  <xsl:template match="view:scope">
    <a hx-target="#queue" hx-swap="outerHTML">
      <xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute>
      <xsl:attribute name="hx-get"><xsl:value-of select="@rows-url"/></xsl:attribute>
      <xsl:attribute name="hx-push-url"><xsl:value-of select="@href"/></xsl:attribute>
      <xsl:attribute name="data-scope"><xsl:value-of select="@name"/></xsl:attribute>
      <xsl:if test="@current = 'true'"><xsl:attribute name="aria-current">true</xsl:attribute></xsl:if>
      <xsl:value-of select="@label"/>
    </a>
  </xsl:template>

  <!-- The rows the serious gate left out, SAID rather than silently absent (ledger #496):
       how many, which words, and the one link that lists them. -->
  <!-- Rows a gate left out, said with the one link that lists them: the severity gate's
       (ledger #496), or the verdict filter's (ledger #704, `@kind`), which in its shown mode
       links back instead. The sentence and the label are src/queue.rs's and src/verdict.rs's. -->
  <xsl:template match="view:hidden">
    <p>
      <xsl:attribute name="class">note hidden-rows <xsl:value-of select="@kind"/></xsl:attribute>
      <xsl:value-of select="."/>
      <xsl:value-of select="' '"/>
      <a hx-target="#queue" hx-swap="outerHTML">
        <xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute>
        <xsl:attribute name="hx-get"><xsl:value-of select="@rows-url"/></xsl:attribute>
        <xsl:attribute name="hx-push-url"><xsl:value-of select="@href"/></xsl:attribute>
        <xsl:value-of select="@label"/>
      </a>
    </p>
  </xsl:template>

  <!-- The trigger's intray depth, which no other face has. ⚠ Four kinds, and three of
       them are NOT a number: "no queue configured", "empty", and "could not be read" are
       different statements and must not render alike (ledger #446). -->
  <xsl:template match="view:intray">
    <p>
      <xsl:attribute name="class">intray <xsl:value-of select="@kind"/></xsl:attribute>
      <xsl:value-of select="."/>
    </p>
  </xsl:template>

  <!-- One repository's read was refused. The page still renders the others: a partial
       answer that says which part is missing beats a whole page replaced by one 403. -->
  <xsl:template match="view:denied">
    <p class="flash error">
      <xsl:value-of select="@repo"/><xsl:text>: </xsl:text><xsl:value-of select="."/>
    </p>
  </xsl:template>

  <!-- ★ One row, and the judge's standing on it (ledger #696): said in WORDS with the judge's
       tag on every row (`@verdict-label`), never by position or color alone. A refuted row
       still waiting for a decision is FOLDED (`@fold`): a closed <details> whose summary says
       what it is and where, with the whole card — the judge's answers and the decision form
       included — one click inside. Ordered last, never hidden. -->
  <xsl:template match="view:finding">
    <li>
      <xsl:attribute name="class">finding <xsl:value-of select="@state"/> verdict <xsl:value-of select="@verdict"/></xsl:attribute>
      <xsl:choose>
        <xsl:when test="@fold = 'true'">
          <details class="verdict-fold">
            <summary>
              <xsl:value-of select="@verdict-label"/><xsl:text> — </xsl:text>
              <xsl:value-of select="@repo"/><xsl:text>/</xsl:text><xsl:value-of select="@where"/>
              <xsl:text> (folded; open it to read what the judge answered, and decide)</xsl:text>
            </summary>
            <xsl:call-template name="finding-card"/>
          </details>
        </xsl:when>
        <xsl:otherwise><xsl:call-template name="finding-card"/></xsl:otherwise>
      </xsl:choose>
    </li>
  </xsl:template>

  <xsl:template name="finding-card">
      <div class="finding-head">
        <span>
          <xsl:attribute name="class">badge sev <xsl:value-of select="@severity"/></xsl:attribute>
          <xsl:value-of select="@severity-label"/>
        </span>
        <xsl:if test="@effective">
          <span class="badge final"><xsl:text>human: </xsl:text><xsl:value-of select="@effective"/></span>
        </xsl:if>
        <span>
          <xsl:attribute name="class">badge state <xsl:value-of select="@state"/></xsl:attribute>
          <xsl:value-of select="@state"/>
        </span>
        <xsl:if test="@orphaned = 'true'"><span class="badge warn">orphaned</span></xsl:if>
        <xsl:if test="@reanchored = 'true'"><span class="badge warn">re-anchored</span></xsl:if>
        <xsl:choose>
          <xsl:when test="@browse-href">
            <a class="finding-where">
              <xsl:attribute name="href"><xsl:value-of select="@browse-href"/></xsl:attribute>
              <xsl:value-of select="@repo"/><xsl:text>/</xsl:text><xsl:value-of select="@where"/>
            </a>
          </xsl:when>
          <xsl:otherwise>
            <span class="finding-where"><xsl:value-of select="@repo"/><xsl:text>/</xsl:text><xsl:value-of select="@where"/></span>
          </xsl:otherwise>
        </xsl:choose>
      </div>
      <p class="finding-body" data-linkify="default"><xsl:value-of select="view:body"/></p>
      <xsl:if test="view:quote">
        <pre class="finding-quote"><xsl:value-of select="view:quote"/></pre>
      </xsl:if>
      <p class="note finding-prov"><xsl:value-of select="@provenance"/></p>
      <xsl:call-template name="verdict-line"/>
      <xsl:apply-templates select="view:prior"/>
      <xsl:apply-templates select="view:decision"/>
      <xsl:apply-templates select="view:reproduce"/>
      <xsl:apply-templates select="view:unsaved"/>
      <xsl:apply-templates select="view:decide"/>
      <xsl:apply-templates select="view:no-form"/>
  </xsl:template>

  <!-- The judge's standing in words, and — when a judge has looked — its four answers, each
       with its reason, one click away. The question names and the answer words are the
       verdict's own (src/verdict.rs reads them off the row); this file spells none. -->
  <xsl:template name="verdict-line">
    <p>
      <xsl:attribute name="class">verdict-line <xsl:value-of select="@verdict"/></xsl:attribute>
      <xsl:value-of select="@verdict-label"/>
    </p>
    <xsl:apply-templates select="view:judge"/>
  </xsl:template>

  <xsl:template match="view:judge">
    <details class="judge-answers">
      <xsl:if test="@open = 'true'"><xsl:attribute name="open">open</xsl:attribute></xsl:if>
      <summary>
        <xsl:text>what the judge answered · </xsl:text><xsl:value-of select="@at"/>
        <xsl:if test="@test-code = 'true'"><xsl:text> · told the site is test code</xsl:text></xsl:if>
      </summary>
      <dl class="judge-answer-list">
        <xsl:apply-templates select="view:answer"/>
      </dl>
    </details>
  </xsl:template>

  <xsl:template match="view:answer">
    <dt><xsl:value-of select="@question"/><xsl:text>: </xsl:text><xsl:value-of select="@answer"/></dt>
    <dd><xsl:value-of select="."/></dd>
  </xsl:template>

  <!-- Where the judge backfill stands (ledger #696), once it has run in this process. -->
  <xsl:template match="view:backfill">
    <p class="intray backfill"><xsl:value-of select="."/></p>
  </xsl:template>

  <!-- The sentence that says the list is ORDERED, and by what (ledger #696). -->
  <xsl:template match="view:order">
    <p class="note judge-order"><xsl:value-of select="."/></p>
  </xsl:template>

  <!-- A like claim on this line was already declined (ledger #475). The mark is information
       beside the same form: the second decision is one click, and a DIFFERENT claim on a
       declined line is visibly different, which withholding could never show. The reason
       is optional because most declines carry none. -->
  <xsl:template match="view:prior">
    <p class="prior-decision">
      <xsl:text>a like claim on this line was </xsl:text><xsl:value-of select="@outcome"/>
      <xsl:if test="@reason"><xsl:text> (</xsl:text><span class="reason-word"><xsl:value-of select="@reason"/></span><xsl:text>)</xsl:text></xsl:if>
      <xsl:text> as </xsl:text><xsl:value-of select="@severity"/>
      <xsl:text> · </xsl:text><xsl:value-of select="@at"/>
      <xsl:if test="view:note"><xsl:text>: </xsl:text><span class="prior-note"><xsl:value-of select="view:note"/></span></xsl:if>
      <xsl:text> · </xsl:text><span class="prior-twin"><xsl:value-of select="@twin-id"/></span>
      <xsl:call-template name="unconfirmed"/>
    </p>
  </xsl:template>

  <!-- A decision already taken. ★ It is final: the form is gone, and the line says what
       undoing it would actually be — deleting the ANNOTATION (a separate, visible act) for
       a publication, and nothing at all for a decline, because the decline is the record. -->
  <xsl:template match="view:decision">
    <div>
      <xsl:attribute name="class">decision <xsl:value-of select="@outcome"/></xsl:attribute>
      <p class="decision-line">
        <xsl:value-of select="@outcome"/>
        <xsl:if test="@reason"><xsl:text> (</xsl:text><span class="reason-word"><xsl:value-of select="@reason"/></span><xsl:text>)</xsl:text></xsl:if>
        <xsl:text> as </xsl:text><xsl:value-of select="@severity"/><xsl:text> · </xsl:text><xsl:value-of select="@at"/>
        <xsl:if test="@reproduced">
          <xsl:text> · </xsl:text><span class="reproduced"><xsl:value-of select="@reproduced"/></span>
        </xsl:if>
        <xsl:call-template name="unconfirmed"/>
      </p>
      <xsl:if test="view:note">
        <p class="decision-note"><xsl:value-of select="view:note"/></p>
      </xsl:if>
      <p class="note"><xsl:value-of select="@undo"/></p>
      <xsl:if test="@minted-href">
        <a class="minted">
          <xsl:attribute name="href"><xsl:value-of select="@minted-href"/></xsl:attribute>
          <xsl:value-of select="@minted"/>
        </a>
      </xsl:if>
    </div>
  </xsl:template>

  <!-- A refused decision's note, when the finding was decided meanwhile and there is no
       form left to draw it back into (ledger #657): shown, never silently dropped. -->
  <xsl:template match="view:unsaved">
    <p class="problem unsaved">
      <xsl:value-of select="@label"/><xsl:value-of select="' '"/><span class="prior-note"><xsl:value-of select="."/></span>
    </p>
  </xsl:template>

  <!-- The human's answer. The `action` is a plain form post as well as an htmx one, so the
       page works with scripting off. ★ The FORM carries the htmx post (ledger #657), so the
       browser's own check of the `required` rating runs before anything is sent; htmx sends
       the pressed button's `name`/`value`, which is the decision on both entrances. A form
       drawn back after a refusal carries the refusal on the row and the focus on its
       first control. -->
  <xsl:template match="view:decide">
    <xsl:if test="@problem">
      <p class="problem">
        <xsl:attribute name="id">problem-<xsl:value-of select="@id"/></xsl:attribute>
        <xsl:value-of select="@problem"/>
      </p>
    </xsl:if>
    <form data-ui-write="" class="decide" method="post" hx-target="#queue" hx-swap="outerHTML">
      <xsl:attribute name="action"><xsl:value-of select="@action"/></xsl:attribute>
      <xsl:attribute name="hx-post"><xsl:value-of select="@action"/></xsl:attribute>
      <xsl:if test="@refused = 'true'"><xsl:attribute name="data-refused">true</xsl:attribute></xsl:if>
      <input type="hidden" name="id"><xsl:attribute name="value"><xsl:value-of select="@id"/></xsl:attribute></input>
      <input type="hidden" name="_state"><xsl:attribute name="value"><xsl:value-of select="@state"/></xsl:attribute></input>
      <input type="hidden" name="_repo"><xsl:attribute name="value"><xsl:value-of select="@repo"/></xsl:attribute></input>
      <!-- The scope the human was looking at, so the re-render after a decision keeps it
           (ledger #496). `_severity` is the page argument; `severity` below is the rating. -->
      <input type="hidden" name="_severity"><xsl:attribute name="value"><xsl:value-of select="@scope"/></xsl:attribute></input>
      <xsl:call-template name="shown-field"/>
      <label class="decide-severity">
        <xsl:text>Severity</xsl:text>
        <select name="severity">
          <xsl:if test="@required = 'true'"><xsl:attribute name="required">required</xsl:attribute></xsl:if>
          <xsl:if test="@problem">
            <xsl:attribute name="autofocus">autofocus</xsl:attribute>
            <xsl:attribute name="aria-describedby">problem-<xsl:value-of select="@id"/></xsl:attribute>
          </xsl:if>
          <xsl:apply-templates select="view:severity-option"/>
        </select>
      </label>
      <!-- The free-text NOTE (`content`), kept on both outcomes: the word beside Decline is
           the category, this is anything a word cannot say. -->
      <label class="decide-reason">
        <xsl:text>Note — kept on both outcomes</xsl:text>
        <textarea name="content" rows="2"><xsl:value-of select="view:note"/></textarea>
      </label>
      <div class="decide-buttons">
        <xsl:apply-templates select="view:decision-option"/>
      </div>
    </form>
  </xsl:template>

  <xsl:template match="view:severity-option">
    <option>
      <xsl:attribute name="value"><xsl:value-of select="@value"/></xsl:attribute>
      <xsl:if test="@selected = 'true'"><xsl:attribute name="selected">selected</xsl:attribute></xsl:if>
      <xsl:if test="@placeholder = 'true'"><xsl:attribute name="disabled">disabled</xsl:attribute></xsl:if>
      <xsl:value-of select="@label"/>
    </option>
  </xsl:template>

  <!-- A decision button — and, for the one decision that takes a reason word, the picker
       grouped WITH it, so the word visibly belongs to Decline and not to the form. The
       words, their order and their meanings (`title`) arrive from src/queue.rs, which reads
       them from the finding contract; this file spells none of them. The adapter drops a
       word sent with any other decision, so a pick followed by Publish still publishes. -->
  <xsl:template match="view:decision-option">
    <xsl:choose>
      <!-- ★ The reproduced box (ledger #696), grouped WITH Publish: the mark is a publish's
           alone, and the note above is where the person says how. Its one value is the
           contract's word, carried in from src/queue.rs. -->
      <xsl:when test="view:reproduced-option">
        <span class="decide-mark">
          <xsl:call-template name="decide-button"/>
          <xsl:apply-templates select="view:reproduced-option"/>
        </span>
      </xsl:when>
      <xsl:when test="view:reason-option">
        <span class="decide-why">
          <xsl:call-template name="decide-button"/>
          <select name="reason" class="decide-why-word" aria-label="reason word, optional">
            <xsl:apply-templates select="view:reason-option"/>
          </select>
        </span>
      </xsl:when>
      <xsl:otherwise><xsl:call-template name="decide-button"/></xsl:otherwise>
    </xsl:choose>
  </xsl:template>

  <xsl:template match="view:reproduced-option">
    <label class="decide-reproduced">
      <input type="checkbox">
        <xsl:attribute name="name">reproduced</xsl:attribute>
        <xsl:attribute name="value"><xsl:value-of select="@value"/></xsl:attribute>
        <xsl:if test="@checked = 'true'"><xsl:attribute name="checked">checked</xsl:attribute></xsl:if>
      </input>
      <xsl:value-of select="' '"/><xsl:value-of select="@label"/>
    </label>
  </xsl:template>

  <!-- ★ The folded "record a reproduction" form on a published finding (ledger #696): a
       revision of the publish that keeps its outcome and rating and adds the mark, the note
       saying how. A refused one comes back OPEN with the note (ledger #657). -->
  <xsl:template match="view:reproduce">
    <details class="reproduce">
      <xsl:if test="@open = 'true'"><xsl:attribute name="open">open</xsl:attribute></xsl:if>
      <summary><xsl:value-of select="@summary-label"/></summary>
      <xsl:if test="@problem">
        <p class="problem">
          <xsl:attribute name="id">problem-<xsl:value-of select="@id"/></xsl:attribute>
          <xsl:value-of select="@problem"/>
        </p>
      </xsl:if>
      <form data-ui-write="" class="decide reproduce" method="post" hx-target="#queue" hx-swap="outerHTML">
        <xsl:attribute name="action"><xsl:value-of select="@action"/></xsl:attribute>
        <xsl:attribute name="hx-post"><xsl:value-of select="@action"/></xsl:attribute>
        <xsl:if test="@problem"><xsl:attribute name="data-refused">true</xsl:attribute></xsl:if>
        <input type="hidden" name="id"><xsl:attribute name="value"><xsl:value-of select="@id"/></xsl:attribute></input>
        <input type="hidden" name="_state"><xsl:attribute name="value"><xsl:value-of select="@state"/></xsl:attribute></input>
        <input type="hidden" name="_repo"><xsl:attribute name="value"><xsl:value-of select="@repo"/></xsl:attribute></input>
        <input type="hidden" name="_severity"><xsl:attribute name="value"><xsl:value-of select="@scope"/></xsl:attribute></input>
        <xsl:call-template name="shown-field"/>
        <input type="hidden" name="decision"><xsl:attribute name="value"><xsl:value-of select="@decision"/></xsl:attribute></input>
        <input type="hidden" name="reproduced"><xsl:attribute name="value"><xsl:value-of select="@reproduced"/></xsl:attribute></input>
        <input type="hidden" name="revises"><xsl:attribute name="value"><xsl:value-of select="@revises"/></xsl:attribute></input>
        <label class="decide-reason">
          <xsl:text>How it was reproduced</xsl:text>
          <textarea name="content" rows="2" required="required">
            <xsl:if test="@problem">
              <xsl:attribute name="autofocus">autofocus</xsl:attribute>
              <xsl:attribute name="aria-describedby">problem-<xsl:value-of select="@id"/></xsl:attribute>
            </xsl:if>
            <xsl:value-of select="view:note"/>
          </textarea>
        </label>
        <div class="decide-buttons">
          <button type="submit" class="decide-button reproduce">Record the reproduction</button>
        </div>
      </form>
    </details>
  </xsl:template>

  <xsl:template name="decide-button">
    <button type="submit" name="decision">
      <xsl:attribute name="value"><xsl:value-of select="@value"/></xsl:attribute>
      <xsl:attribute name="class">decide-button <xsl:value-of select="@value"/></xsl:attribute>
      <xsl:value-of select="@label"/>
    </button>
  </xsl:template>

  <xsl:template match="view:reason-option">
    <option>
      <xsl:attribute name="value"><xsl:value-of select="@value"/></xsl:attribute>
      <xsl:if test="@title != ''"><xsl:attribute name="title"><xsl:value-of select="@title"/></xsl:attribute></xsl:if>
      <!-- The batch pickers (ledger #506) pre-select a word where there is one to pre-select,
           else an empty placeholder: LOCKED where a word must be chosen (it cannot be
           submitted), choosable where the word is optional (ledger #508: the batch-wide
           fallback, and a member's own picker under it). The single-finding picker carries
           none of these attributes. -->
      <xsl:if test="@selected = 'true'"><xsl:attribute name="selected">selected</xsl:attribute></xsl:if>
      <xsl:if test="@locked = 'true'"><xsl:attribute name="disabled">disabled</xsl:attribute></xsl:if>
      <xsl:value-of select="@label"/>
    </option>
  </xsl:template>

  <!-- ⚠ The manifold went quiet: the finding resource did not describe its menus, so this
       page renders NO form rather than inventing one. -->
  <xsl:template match="view:no-form">
    <p class="note warn"><xsl:value-of select="."/></p>
  </xsl:template>

  <!-- ============================================================ a ledger -->

  <xsl:template name="ledger">
    <section id="ledger" class="ledger">
      <!-- The token this part answers to (ledger #4682): a named view of this page
           (`/view/{name}`) is redrawn by it, as the page at its own address is. -->
      <xsl:if test="@ledger != ''">
        <xsl:attribute name="data-rev-src">/l/<xsl:value-of select="@ledger"/>/rev</xsl:attribute>
      </xsl:if>
      <xsl:if test="@rev-at != ''">
        <xsl:attribute name="data-rev-at"><xsl:value-of select="@rev-at"/></xsl:attribute>
      </xsl:if>
      <header class="ledger-head">
        <h1><xsl:value-of select="@title"/></h1>
        <xsl:apply-templates select="view:union"/>
        <nav class="filters" aria-label="Status">
          <xsl:call-template name="status-link"><xsl:with-param name="status" select="'open'"/></xsl:call-template>
          <xsl:call-template name="status-link"><xsl:with-param name="status" select="'closed'"/></xsl:call-template>
          <xsl:call-template name="status-link"><xsl:with-param name="status" select="'all'"/></xsl:call-template>
          <xsl:if test="@ledger != ''">
            <a class="doctor-link"><xsl:attribute name="href">/l/<xsl:value-of select="@ledger"/>/doctor</xsl:attribute>doctor</a>
          </xsl:if>
        </nav>
        <form class="search" method="get" role="search" hx-target="#ledger" hx-swap="outerHTML">
          <xsl:attribute name="action"><xsl:value-of select="@page-url"/></xsl:attribute>
          <xsl:attribute name="hx-get"><xsl:value-of select="@items-url"/></xsl:attribute>
          <input type="hidden" name="status"><xsl:attribute name="value"><xsl:value-of select="@status"/></xsl:attribute></input>
          <input type="hidden" name="limit"><xsl:attribute name="value"><xsl:value-of select="@limit"/></xsl:attribute></input>
          <!-- A union page (ledger #3216): a search keeps the ledgers it lists. -->
          <xsl:if test="@projects != ''">
            <input type="hidden" name="projects"><xsl:attribute name="value"><xsl:value-of select="@projects"/></xsl:attribute></input>
          </xsl:if>
          <xsl:if test="@ledgers != ''">
            <input type="hidden" name="ledgers"><xsl:attribute name="value"><xsl:value-of select="@ledgers"/></xsl:attribute></input>
          </xsl:if>
          <div class="search-field">
            <label for="search-text">Search titles or go to an item number</label>
            <input id="search-text" type="search" name="text" aria-describedby="search-text-help">
              <xsl:attribute name="value"><xsl:value-of select="@text"/></xsl:attribute>
            </input>
          </div>
          <div class="search-field">
            <label for="search-phrase">Exact phrase in the title</label>
            <input id="search-phrase" type="search" name="phrase" aria-describedby="search-phrase-help">
              <xsl:attribute name="value"><xsl:value-of select="@phrase"/></xsl:attribute>
            </input>
          </div>
          <div class="search-field">
            <label for="search-labels">Labels (all must match)</label>
            <input id="search-labels" name="labels" type="text" aria-describedby="label-filter-help">
              <xsl:attribute name="value"><xsl:value-of select="@labels"/></xsl:attribute>
            </input>
          </div>
          <div class="search-field">
            <label for="search-without">Without (none may match)</label>
            <input id="search-without" name="without" type="text" aria-describedby="label-filter-help">
              <xsl:attribute name="value"><xsl:value-of select="@without"/></xsl:attribute>
            </input>
          </div>
          <div class="search-field">
            <label for="search-priority">Priority (any may match)</label>
            <input id="search-priority" name="priority" type="text" aria-describedby="priority-filter-help"><xsl:attribute name="value"><xsl:value-of select="@priority"/></xsl:attribute></input>
          </div>
          <div class="search-field">
            <label for="search-sort">Sort</label>
            <input id="search-sort" name="sort" type="text" aria-describedby="sort-filter-help"><xsl:attribute name="value"><xsl:value-of select="@sort"/></xsl:attribute></input>
          </div>
          <button type="submit" class="quiet">Search</button>
          <p id="search-text-help" class="note">Enter an item number, such as 42 or #42, to go to that item.</p>
          <p id="label-filter-help" class="note">Separate labels with commas.</p>
          <p id="priority-filter-help" class="note">Separate priorities with commas: 0, 1, 2, 3, 4 or none (unset).</p>
          <p id="search-phrase-help" class="note">The words must appear in this order, next to each other. Case does not matter.</p>
          <p id="sort-filter-help" class="note">Separate sort keys with commas: priority, created, modified, number or landing. Prefix a key with - for descending order. Default: -modified. With a search or a phrase, enter relevance by itself for the most relevant items first.</p>
        </form>
        <xsl:apply-templates select="view:relevance | view:relevance-off"/>
      </header>
      <xsl:apply-templates select="view:project-views"/>
      <xsl:apply-templates select="view:save-filter"/>
      <xsl:apply-templates select="view:label-filters"/>
      <xsl:apply-templates select="view:groups"/>
      <xsl:apply-templates select="view:slot[@name = 'chart']"/>
      <!-- Ledger #5488: a row's close the ledger refused. The list can be long and the row far
           below, so the sentence is an alert and takes the focus, which brings it into view:
           said only here, a row that stays open reads as a press that did nothing. -->
      <xsl:choose>
        <xsl:when test="view:flash/@kind = 'error'">
          <p id="write-refused" class="flash error write-refused" role="alert" tabindex="-1" autofocus="autofocus">
            <strong>Not done: </strong><xsl:value-of select="view:flash"/>
          </p>
        </xsl:when>
        <xsl:otherwise><xsl:apply-templates select="view:flash"/></xsl:otherwise>
      </xsl:choose>
      <xsl:if test="@can-write = 'true'">
        <noscript><p class="panel">Filing an item requires JavaScript.</p></noscript>
        <form data-ui-write="" class="panel file" method="post" action="/act" hx-post="/act" hx-target="#ledger" hx-swap="outerHTML">
          <input type="hidden" name="_action" value="append"/>
          <input type="hidden" name="_then" value="items"/>
          <input type="hidden" name="_ledger"><xsl:attribute name="value"><xsl:value-of select="@ledger"/></xsl:attribute></input>
          <input type="hidden" name="_status"><xsl:attribute name="value"><xsl:value-of select="@status"/></xsl:attribute></input>
          <input type="hidden" name="_labels"><xsl:attribute name="value"><xsl:value-of select="@labels"/></xsl:attribute></input>
          <input type="hidden" name="_without"><xsl:attribute name="value"><xsl:value-of select="@without"/></xsl:attribute></input>
          <input type="hidden" name="_text"><xsl:attribute name="value"><xsl:value-of select="@text"/></xsl:attribute></input>
          <input type="hidden" name="_limit"><xsl:attribute name="value"><xsl:value-of select="@limit"/></xsl:attribute></input>
          <input type="hidden" name="_ledgers"><xsl:attribute name="value"><xsl:value-of select="@ledgers"/></xsl:attribute></input>
          <input type="hidden" name="_projects"><xsl:attribute name="value"><xsl:value-of select="@projects"/></xsl:attribute></input>
          <input type="hidden" name="_priority"><xsl:attribute name="value"><xsl:value-of select="@priority"/></xsl:attribute></input>
          <input type="hidden" name="_sort"><xsl:attribute name="value"><xsl:value-of select="@sort"/></xsl:attribute></input>
          <label for="file-content">File an item<xsl:if test="@ledgers != '' or @projects != ''"> in <xsl:value-of select="@ledger"/></xsl:if> — first line is the title, then a blank line, then the body</label>
          <textarea id="file-content" name="content" rows="3" required="required"></textarea>
          <details>
            <summary>More fields</summary>
            <div class="grid">
              <label>Priority
                <select name="priority">
                  <option value="">unset</option>
                  <option value="0">0 highest</option>
                  <option value="1">1</option>
                  <option value="2">2</option>
                  <option value="3">3</option>
                  <option value="4">4 lowest</option>
                </select>
              </label>
              <label>Labels <input type="text" name="labels" placeholder="comma, separated"/></label>
              <label>About <input type="text" name="about" placeholder="resource IRIs, space separated"/></label>
              <label>Revision <input type="text" name="revision" placeholder="commit sha or tag"/></label>
            </div>
          </details>
          <button type="submit">File</button>
        </form>
      </xsl:if>
      <div class="listing-body">
        <div class="listing-results">
      <!-- ⚠ `@has-rows`, not `count(rdf:RDF/ledger:Item)`: the rows are rendered in chunks
           apart from this shell (ledger #519), so the shell holds none of them and the
           count is the Rust side's (`web::Count`), evaluated once. -->
      <xsl:if test="@has-rows = 'false'">
        <!-- Ledger #4130: a refused "most relevant" order lists nothing, and says why rather
             than "No items match", which would be false. -->
        <xsl:choose>
          <xsl:when test="@refused != ''"><p class="empty"><xsl:value-of select="@count"/></p></xsl:when>
          <xsl:otherwise><p class="empty">No items match.</p></xsl:otherwise>
        </xsl:choose>
      </xsl:if>
      <!-- ⚠ What this page rendered and what the filter MATCHED are different numbers, and
           the page says both: a listing that reports its own length as the total is the
           defect in #419, one surface over. The sentence and the link are built in Rust
           (`web::Count`) because the engine has no variables to build them with. -->
      <xsl:if test="@has-rows = 'true'">
        <p class="count">
          <span class="how-many"><xsl:value-of select="@count"/></span>
          <xsl:if test="@more = 'true'">
            <a class="more" hx-target="#ledger" hx-swap="outerHTML">
              <xsl:attribute name="href"><xsl:value-of select="@more-url"/></xsl:attribute>
              <xsl:attribute name="hx-get"><xsl:value-of select="@more-items-url"/></xsl:attribute>
              <xsl:attribute name="hx-push-url"><xsl:value-of select="@more-url"/></xsl:attribute>
              <xsl:value-of select="@more-label"/>
            </a>
          </xsl:if>
          <!-- A page that cannot grow pages ON, by `offset=` (#419): every item is reachable,
               whatever the ledger holds. -->
          <xsl:if test="@next = 'true'">
            <a class="more" hx-target="#ledger" hx-swap="outerHTML">
              <xsl:attribute name="href"><xsl:value-of select="@next-url"/></xsl:attribute>
              <xsl:attribute name="hx-get"><xsl:value-of select="@next-items-url"/></xsl:attribute>
              <xsl:attribute name="hx-push-url"><xsl:value-of select="@next-url"/></xsl:attribute>
              <xsl:value-of select="@next-label"/>
            </a>
          </xsl:if>
        </p>
        <ol class="items">
          <xsl:apply-templates select="rdf:RDF/ledger:Item">
            <xsl:sort select="view:landing"/>
            <xsl:sort select="dcterms:modified" order="descending"/>
          </xsl:apply-templates>
          <xsl:apply-templates select="view:slot[@name = 'items']"/>
        </ol>
      </xsl:if>
        </div>
        <aside class="listing-facet-panel" aria-labelledby="listing-facet-title">
          <h2 id="listing-facet-title">Labels and priorities</h2>
          <p><a><xsl:attribute name="href"><xsl:value-of select="@facet-url"/>&amp;page=true</xsl:attribute>Open labels and priority counts</a></p>
          <div id="listing-facet" hx-trigger="load" hx-target="this" hx-swap="outerHTML" data-ui-quiet="true">
            <xsl:attribute name="hx-get"><xsl:value-of select="@facet-url"/></xsl:attribute>
            <p>Counts load separately from the list. With scripts off, open the counts link.</p>
          </div>
        </aside>
      </div>
    </section>
  </xsl:template>

  <xsl:template match="view:facet">
    <div id="listing-facet" data-loaded="true">
      <xsl:attribute name="data-rev-src">/l/<xsl:value-of select="@ledger"/>/rev</xsl:attribute>
      <xsl:attribute name="data-rev-at"><xsl:value-of select="@rev-at"/></xsl:attribute>
      <p>Counts cover the whole filtered list, including items on other pages. Include keeps only items with that label; Exclude leaves them out. Priority counts are informational.</p>
      <xsl:choose>
        <xsl:when test="@empty = 'true'"><p>No labels or priorities match.</p></xsl:when>
        <xsl:otherwise>
          <!-- The whole page (page=true) has an h1 above this; the panel on the ledger page an h2. -->
          <xsl:if test="@labels = 'true'">
            <xsl:choose>
              <xsl:when test="../@full = 'true'"><h2>Labels</h2></xsl:when>
              <xsl:otherwise><h3>Labels</h3></xsl:otherwise>
            </xsl:choose>
            <ul class="facet-terms"><xsl:apply-templates select="view:slot[@name = 'facet-label']"/></ul>
          </xsl:if>
          <xsl:if test="@priorities = 'true'">
            <xsl:choose>
              <xsl:when test="../@full = 'true'"><h2>Priorities</h2></xsl:when>
              <xsl:otherwise><h3>Priorities</h3></xsl:otherwise>
            </xsl:choose>
            <ul class="facet-terms"><xsl:apply-templates select="view:slot[@name = 'facet-priority']"/></ul>
          </xsl:if>
        </xsl:otherwise>
      </xsl:choose>
    </div>
  </xsl:template>

  <!-- One row: the term and its count first, then Include and Exclude. The term is not
       repeated on screen; each link's hidden words name it ("Include label http"), and its
       name begins with the visible word (WCAG 2.5.3). -->
  <xsl:template match="view:facet-term">
    <li>
      <span class="facet-term"><xsl:value-of select="@term"/></span><xsl:value-of select="' '"/><span class="facet-count">(<xsl:value-of select="@count"/>)</span>
      <xsl:if test="@include != ''">
        <xsl:value-of select="' '"/>
        <span class="facet-actions">
          <a class="facet-action"><xsl:attribute name="href"><xsl:value-of select="@include"/></xsl:attribute>Include<span class="sr-only"><xsl:value-of select="concat(' label ', @term)"/></span></a>
          <xsl:value-of select="' '"/>
          <a class="facet-action"><xsl:attribute name="href"><xsl:value-of select="@exclude"/></xsl:attribute>Exclude<span class="sr-only"><xsl:value-of select="concat(' label ', @term)"/></span></a>
        </span>
      </xsl:if>
    </li>
  </xsl:template>

  <!-- A union page (ledger #3216) says in words which ledgers its rows are from, and which
       asked-for ledgers this grant left out; each row's number then carries its ledger. -->
  <xsl:template match="view:union">
    <p class="note union"><xsl:value-of select="."/></p>
  </xsl:template>

  <xsl:template match="view:label-filters">
    <div class="active-filters">
      <p>Label filters in force.<xsl:if test="@chart = 'true'"> The chart counts this status across all labels and priorities.</xsl:if><xsl:value-of select="' '"/><a><xsl:attribute name="href"><xsl:value-of select="@clear"/></xsl:attribute>Clear label filters</a></p>
      <ul><xsl:apply-templates select="view:filter-term"/></ul>
    </div>
  </xsl:template>

  <xsl:template match="view:filter-term">
    <li><xsl:value-of select="@description"/><xsl:text>: </xsl:text><strong><xsl:value-of select="@term"/></strong><xsl:text>. </xsl:text>
      <a><xsl:attribute name="href"><xsl:value-of select="@remove"/></xsl:attribute>Remove <xsl:value-of select="@term"/></a><xsl:text> · </xsl:text>
      <a><xsl:attribute name="href"><xsl:value-of select="@move"/></xsl:attribute><xsl:value-of select="@action"/><xsl:value-of select="' '"/><xsl:value-of select="@term"/></a>
    </li>
  </xsl:template>

  <xsl:template match="view:display-chip">
    <span><xsl:attribute name="class">badge <xsl:value-of select="@kind"/><xsl:if test="@in-flight = 'true'"> in-flight</xsl:if><xsl:if test="@look != 'plain'"> display-<xsl:value-of select="@look"/></xsl:if></xsl:attribute><xsl:value-of select="."/></span>
  </xsl:template>

  <xsl:template name="group-page">
    <section class="panel" id="group-page" tabindex="-1">
      <xsl:attribute name="data-rev-src">/l/<xsl:value-of select="@ledger"/>/rev</xsl:attribute>
      <xsl:attribute name="data-rev-at"><xsl:value-of select="@rev-at"/></xsl:attribute>
      <h1><xsl:value-of select="@title"/></h1>
      <p><a><xsl:attribute name="href"><xsl:value-of select="@ledger-url"/></xsl:attribute>Back to ledger</a></p>
      <p><xsl:value-of select="@count"/></p>
      <nav aria-label="Group item status">
        <a><xsl:attribute name="href"><xsl:value-of select="@group-url"/>?status=all</xsl:attribute>All items</a><xsl:text> · </xsl:text>
        <a><xsl:attribute name="href"><xsl:value-of select="@group-url"/>?status=open</xsl:attribute>Open items</a><xsl:text> · </xsl:text>
        <a><xsl:attribute name="href"><xsl:value-of select="@group-url"/>?status=closed</xsl:attribute>Closed items</a>
      </nav>
      <xsl:apply-templates select="view:groups"/>
      <ol class="items"><xsl:apply-templates select="view:slot[@name = 'items']"/></ol>
      <xsl:if test="@next != ''"><p><a><xsl:attribute name="href"><xsl:value-of select="@next"/></xsl:attribute>Next items</a></p></xsl:if>
    </section>
  </xsl:template>

  <xsl:template match="view:groups">
    <section class="panel label-groups" aria-labelledby="label-groups-title">
      <h2 id="label-groups-title">Label groups</h2>
      <p>All members in each readable ledger, including closed items, as of this page load. Reload for current counts.</p>
      <h3>Active groups</h3>
      <xsl:choose><xsl:when test="view:group-open/view:label-group"><ul><xsl:apply-templates select="view:group-open/view:label-group"/></ul></xsl:when><xsl:otherwise><p>No active groups.</p></xsl:otherwise></xsl:choose>
      <h3>Closed groups</h3>
      <xsl:choose><xsl:when test="view:group-closed/view:label-group"><ul><xsl:apply-templates select="view:group-closed/view:label-group"/></ul></xsl:when><xsl:otherwise><p>No closed groups.</p></xsl:otherwise></xsl:choose>
    </section>
  </xsl:template>
  <xsl:template match="view:label-group">
    <li><a><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:value-of select="@label"/><xsl:text> (</xsl:text><xsl:value-of select="@ledger"/>)</a><xsl:text>: </xsl:text><xsl:value-of select="@counts"/></li>
  </xsl:template>

  <xsl:template match="view:label-chip">
    <span class="label-actions">
      <a><xsl:attribute name="class">badge label<xsl:if test="@look != 'plain'"> display-<xsl:value-of select="@look"/></xsl:if></xsl:attribute><xsl:attribute name="href"><xsl:value-of select="@include"/></xsl:attribute><xsl:if test="@ledger"><span class="sr-only">label </span></xsl:if><xsl:value-of select="@term"/><xsl:if test="@ledger"><span class="sr-only">: show items in ledger <xsl:value-of select="@ledger"/> with this label</span></xsl:if></a>
      <xsl:if test="@exclude"><xsl:value-of select="' '"/><a class="note"><xsl:attribute name="href"><xsl:value-of select="@exclude"/></xsl:attribute>Exclude <xsl:value-of select="@term"/></a></xsl:if>
    </span>
  </xsl:template>

  <xsl:template name="status-link">
    <xsl:param name="status"/>
    <a hx-target="#ledger" hx-swap="outerHTML">
      <xsl:attribute name="href"><xsl:value-of select="@page-url"/>?status=<xsl:value-of select="$status"/><xsl:value-of select="@status-tail"/></xsl:attribute>
      <xsl:attribute name="hx-get"><xsl:value-of select="@items-url"/>?status=<xsl:value-of select="$status"/><xsl:value-of select="@status-tail"/></xsl:attribute>
      <xsl:attribute name="hx-push-url"><xsl:value-of select="@page-url"/>?status=<xsl:value-of select="$status"/><xsl:value-of select="@status-tail"/></xsl:attribute>
      <xsl:if test="@status = $status"><xsl:attribute name="aria-current">true</xsl:attribute></xsl:if>
      <xsl:value-of select="$status"/>
    </a>
  </xsl:template>

  <!-- One row of a ledger listing: the default rendering of a ledger:Item. -->
  <xsl:template match="ledger:Item">
    <li>
      <xsl:attribute name="class">row <xsl:value-of select="view:status"/></xsl:attribute>
      <span class="num"><xsl:value-of select="view:localNumber"/></span>
      <a class="title">
        <xsl:attribute name="href"><xsl:value-of select="view:href"/></xsl:attribute>
        <xsl:value-of select="dcterms:title"/><span class="sr-only"> (in <xsl:value-of select="view:ledger"/>)</span>
      </a>
      <span class="badges">
        <xsl:call-template name="badges"/>
      </span>
      <xsl:if test="view:canWrite = 'true' and not(view:linked)">
        <xsl:if test="view:status = 'open'">
          <form data-ui-write="" class="inline" method="post" action="/act" hx-post="/act" hx-target="#ledger" hx-swap="outerHTML">
            <input type="hidden" name="_action" value="close"/>
            <input type="hidden" name="_then" value="items"/>
            <input type="hidden" name="_ledger"><xsl:attribute name="value"><xsl:value-of select="view:ledger"/></xsl:attribute></input>
            <input type="hidden" name="_status"><xsl:attribute name="value"><xsl:value-of select="view:listStatus"/></xsl:attribute></input>
            <!-- The list this row is on, for the listing `/act` answers with. A part not in use is
                 left out: src/web.rs::Act reads an empty field as absent, and 50 rows of them
                 were 16 KB of the page (ledger #5488, tests/page-budgets.toml). -->
            <xsl:if test="view:listLabels != ''"><input type="hidden" name="_labels"><xsl:attribute name="value"><xsl:value-of select="view:listLabels"/></xsl:attribute></input></xsl:if>
            <xsl:if test="view:listWithout != ''"><input type="hidden" name="_without"><xsl:attribute name="value"><xsl:value-of select="view:listWithout"/></xsl:attribute></input></xsl:if>
            <xsl:if test="view:listText != ''"><input type="hidden" name="_text"><xsl:attribute name="value"><xsl:value-of select="view:listText"/></xsl:attribute></input></xsl:if>
            <xsl:if test="view:listLimit != ''"><input type="hidden" name="_limit"><xsl:attribute name="value"><xsl:value-of select="view:listLimit"/></xsl:attribute></input></xsl:if>
            <input type="hidden" name="_listLedger"><xsl:attribute name="value"><xsl:value-of select="view:listLedger"/></xsl:attribute></input>
            <xsl:if test="view:listLedgers != ''"><input type="hidden" name="_ledgers"><xsl:attribute name="value"><xsl:value-of select="view:listLedgers"/></xsl:attribute></input></xsl:if>
            <xsl:if test="view:listProjects != ''"><input type="hidden" name="_projects"><xsl:attribute name="value"><xsl:value-of select="view:listProjects"/></xsl:attribute></input></xsl:if>
            <xsl:if test="view:listPriority != ''"><input type="hidden" name="_priority"><xsl:attribute name="value"><xsl:value-of select="view:listPriority"/></xsl:attribute></input></xsl:if>
            <xsl:if test="view:listSort != ''"><input type="hidden" name="_sort"><xsl:attribute name="value"><xsl:value-of select="view:listSort"/></xsl:attribute></input></xsl:if>
            <input type="hidden" name="item"><xsl:attribute name="value"><xsl:value-of select="view:iri"/></xsl:attribute></input>
            <!-- Ledger #5488: the row as the listing drew it. A claim, an edit, a close or a
                 hand-back since then refuses this close, and the listing comes back saying
                 what changed, with this row drawn as it is now. -->
            <xsl:call-template name="guard"><xsl:with-param name="claim" select="'true'"/></xsl:call-template>
            <button type="submit" class="quiet small">
              <xsl:choose>
                <!-- The row a refusal is about: its button says what going ahead will do. -->
                <xsl:when test="view:goAhead">
                  <xsl:attribute name="aria-describedby">write-refused</xsl:attribute>
                  <xsl:value-of select="view:goAhead"/><span class="sr-only"> (<xsl:value-of select="view:short"/>)</span>
                </xsl:when>
                <xsl:otherwise>
                  <xsl:attribute name="aria-label">Close <xsl:value-of select="view:short"/> with the ledger's default reason<xsl:if test="ledger:claimedBy"> and end <xsl:value-of select="ledger:claimedBy"/>'s claim</xsl:if></xsl:attribute>
                  Close
                </xsl:otherwise>
              </xsl:choose>
            </button>
          </form>
        </xsl:if>
      </xsl:if>
      <xsl:if test="view:canUnlink = 'true'">
        <form data-ui-write="" class="inline" method="post" action="/act" hx-post="/act" hx-target="#item" hx-swap="outerHTML">
          <input type="hidden" name="_action" value="link"/>
          <input type="hidden" name="_verb" value="Delete"/>
          <input type="hidden" name="_then" value="card"/>
          <input type="hidden" name="_ledger"><xsl:attribute name="value"><xsl:value-of select="view:sourceLedger"/></xsl:attribute></input>
          <input type="hidden" name="_id"><xsl:attribute name="value"><xsl:value-of select="view:sourceId"/></xsl:attribute></input>
          <input type="hidden" name="item"><xsl:attribute name="value"><xsl:value-of select="view:sourceItem"/></xsl:attribute></input>
          <input type="hidden" name="content"><xsl:attribute name="value"><xsl:value-of select="view:target"/></xsl:attribute></input>
          <input type="hidden" name="type"><xsl:attribute name="value"><xsl:value-of select="view:rel"/></xsl:attribute></input>
          <button type="submit" class="quiet small"><xsl:attribute name="aria-label">Unlink <xsl:value-of select="dcterms:title"/> (<xsl:value-of select="view:rel"/>)</xsl:attribute>Unlink</button>
        </form>
      </xsl:if>
    </li>
  </xsl:template>

  <!-- An author who is not the committer is a claim, and the words say so (ledger #2836). -->
  <xsl:template name="author-claim">
    <xsl:if test="view:authorStatus">
      <xsl:text> (</xsl:text><xsl:value-of select="view:authorStatus"/>
      <xsl:if test="view:committer">, committed by <xsl:value-of select="view:committer"/></xsl:if>
      <xsl:text>)</xsl:text>
    </xsl:if>
  </xsl:template>

  <xsl:template name="badges">
    <span>
      <xsl:attribute name="class">badge <xsl:value-of select="view:status"/></xsl:attribute>
      <xsl:value-of select="view:status"/>
      <xsl:if test="view:reason"> · <xsl:value-of select="view:reason"/></xsl:if>
    </span>
    <span class="badge priority"><xsl:value-of select="view:priority"/></span>
    <!-- Ledger #3195: the hub's own facts, each one badge whose words carry it (color is only
         emphasis): the lifecycle state, in flight when the lifecycle document says so; the
         claim's holder, an expired lease said in words; and whom a handed-back item awaits. -->
    <xsl:if test="view:deferred = 'true'"><span class="badge deferred">deferred</span></xsl:if>
    <xsl:if test="ledger:claimedBy">
      <span>
        <xsl:attribute name="class">badge claimed<xsl:if test="view:leaseExpired = 'true'"> expired</xsl:if></xsl:attribute>
        <xsl:text>claimed by </xsl:text><xsl:value-of select="ledger:claimedBy"/>
        <xsl:if test="view:leaseExpired = 'true'"> · lease expired</xsl:if>
      </span>
    </xsl:if>
    <xsl:if test="view:awaiting"><span class="badge awaiting">awaiting <xsl:value-of select="view:awaiting"/></span></xsl:if>
    <!-- Ledger #3217: the open items that block this one, named (src/web.rs::enrich_blocked):
         a number in this ledger, `ledger id` in another, an IRI where the viewer cannot read. -->
    <xsl:if test="view:blockedBy"><span class="badge blocked">blocked by <xsl:value-of select="view:blockedBy"/></span></xsl:if>
    <xsl:choose>
      <xsl:when test="view:label-chip or view:display-chip"><xsl:apply-templates select="view:label-chip | view:display-chip"><xsl:sort select="@order" data-type="number"/><xsl:sort select="@kind"/><xsl:sort select="@term"/></xsl:apply-templates></xsl:when>
      <xsl:otherwise><xsl:for-each select="ledger:label"><span class="badge label"><xsl:value-of select="."/></span></xsl:for-each></xsl:otherwise>
    </xsl:choose>
  </xsl:template>

  <!-- Ledger #1617: the configured lifecycle, with counts from the viewer's ledger. -->
  <xsl:template match="view:lifecycle">
    <section id="lifecycle" class="panel lifecycle" aria-labelledby="lifecycle-title">
      <xsl:attribute name="data-rev-src">/l/<xsl:value-of select="@ledger"/>/rev</xsl:attribute>
      <xsl:attribute name="data-rev-at"><xsl:value-of select="@rev-at"/></xsl:attribute>
      <p class="crumbs"><a><xsl:attribute name="href"><xsl:value-of select="@ledger-href"/></xsl:attribute><xsl:value-of select="@ledger"/></a></p>
      <h1 id="lifecycle-title"><xsl:value-of select="@name"/><xsl:text> lifecycle</xsl:text></h1>
      <p class="note"><xsl:value-of select="view:summary"/></p>
      <p>In-flight items are worked under a claim. A drain names who picks up an item parked in a state.</p>
      <p>Counts include open and closed items. An item with no explicit state is filed. Counts are as of this page load.</p>
      <div class="table-wrap" tabindex="0" role="region" aria-labelledby="lifecycle-table-title">
        <table>
          <caption id="lifecycle-table-title">States in lifecycle order</caption>
          <thead><tr><th scope="col">State</th><th scope="col">In flight</th><th scope="col">Drain</th><th scope="col">Items</th></tr></thead>
          <tbody><xsl:apply-templates select="view:lifecycle-state"/></tbody>
        </table>
      </div>
      <p>Items with unrecognized or multiple states need attention. <a><xsl:attribute name="href"><xsl:value-of select="@doctor-href"/></xsl:attribute>Check this ledger with Doctor</a>.</p>
    </section>
  </xsl:template>

  <xsl:template match="view:lifecycle-state">
    <tr><th scope="row"><xsl:value-of select="@name"/></th><td><xsl:value-of select="@in-flight"/></td><td><xsl:value-of select="@drain"/></td><td><xsl:value-of select="@count"/></td></tr>
  </xsl:template>

  <!-- ============================================================ the doctor -->

  <!-- Ledger #775: the doctor's five checks and what they found, read-only. Each problem
       names its item, says what is wrong and gives the ledger's remedy as text; nothing on
       this page acts, because the doctor never repairs. -->
  <xsl:template match="view:doctor">
    <section id="doctor" class="panel doctor" aria-labelledby="doctor-title">
      <xsl:attribute name="data-rev-src">/l/<xsl:value-of select="@ledger"/>/rev</xsl:attribute>
      <xsl:attribute name="data-rev-at"><xsl:value-of select="@rev-at"/></xsl:attribute>
      <p class="crumbs"><a><xsl:attribute name="href"><xsl:value-of select="@ledger-href"/></xsl:attribute><xsl:value-of select="@ledger"/></a></p>
      <h1 id="doctor-title">Doctor</h1>
      <!-- Ledger #1604: ONE sentence, in reading order, never a grid (`.meta` is the item
           card's two-column `<dl>` layout and split this into cells). The lifecycle links to
           its states; the checked time is when the doctor's CACHED answer last ran, which is
           deliberate (ledger #1567), so the page says so. -->
      <p class="doctor-scope">
        <xsl:text>Judged against the </xsl:text>
        <a><xsl:attribute name="href"><xsl:value-of select="@lifecycle-href"/></xsl:attribute><xsl:value-of select="@lifecycle"/><xsl:text> lifecycle</xsl:text></a>
        <xsl:text> · checked </xsl:text>
        <time><xsl:attribute name="datetime"><xsl:value-of select="@checked-at"/></xsl:attribute><xsl:value-of select="@checked"/></time>
        <xsl:text> (when this cached check last ran) · checks: </xsl:text><xsl:value-of select="@checks"/>
      </p>
      <xsl:choose>
        <xsl:when test="@count = '0'"><p class="empty">None of these checks found a problem.</p></xsl:when>
        <xsl:otherwise>
          <p><xsl:value-of select="@count"/><xsl:text> problem(s). Nothing here is repaired: each remedy is a judgment for whoever reads it.</xsl:text></p>
          <ol class="plain doctor-list">
            <xsl:for-each select="view:problem">
              <li>
                <span class="badge"><xsl:value-of select="@check"/></span>
                <xsl:value-of select="' '"/>
                <a><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:value-of select="@item"/></a>
                <p class="detail"><xsl:value-of select="view:detail"/></p>
                <p class="remedy"><xsl:text>remedy: </xsl:text><code><xsl:value-of select="view:remedy"/></code></p>
              </li>
            </xsl:for-each>
          </ol>
        </xsl:otherwise>
      </xsl:choose>
    </section>
  </xsl:template>

  <!-- ============================================================ one item -->

  <xsl:template match="view:link-group">
    <div class="link-group">
      <h3><xsl:value-of select="@relation"/><xsl:text> · </xsl:text><xsl:value-of select="@ledger"/></h3>
      <p class="count"><xsl:value-of select="view:rollup"/></p>
      <ol class="items"><xsl:apply-templates select="view:slot"/></ol>
    </div>
  </xsl:template>

  <xsl:template match="view:sessions">
    <section class="panel sessions" aria-labelledby="sessions-title">
      <h2 id="sessions-title">Agent sessions</h2>
      <xsl:choose>
        <xsl:when test="@refused"><p class="note"><xsl:value-of select="@refused"/></p></xsl:when>
        <xsl:otherwise>
          <p class="note">
            <xsl:value-of select="@count"/>
            <xsl:text>, newest first, as each agent reported it when it handed the item back. A field the agent did not report reads “not reported”. Times are UTC.</xsl:text>
          </p>
          <div class="table-wrap" tabindex="0" role="region" aria-labelledby="sessions-table-title">
            <table class="sessions-table">
              <caption id="sessions-table-title">Agent sessions on this item, one row each, newest first</caption>
              <thead>
                <tr>
                  <th scope="col">Session</th>
                  <th scope="col">Recorded</th>
                  <th scope="col">Machine</th>
                  <th scope="col">Harness</th>
                  <th scope="col">Model</th>
                  <th scope="col">Exit status</th>
                  <th scope="col">Wall-clock time</th>
                  <th scope="col">Turns</th>
                  <th scope="col">Input tokens</th>
                  <th scope="col">Cached input tokens</th>
                  <th scope="col">Cache creation tokens</th>
                  <th scope="col">Output tokens</th>
                </tr>
              </thead>
              <tbody>
                <xsl:for-each select="view:session">
                  <tr>
                    <th scope="row"><code><xsl:value-of select="@id"/></code></th>
                    <td>
                      <xsl:choose>
                        <xsl:when test="@datetime != ''"><time datetime="{@datetime}"><xsl:value-of select="@recorded"/></time></xsl:when>
                        <xsl:otherwise><xsl:value-of select="@recorded"/></xsl:otherwise>
                      </xsl:choose>
                    </td>
                    <td><xsl:value-of select="@machine"/></td>
                    <td><xsl:value-of select="@harness"/></td>
                    <td><xsl:value-of select="@model"/></td>
                    <td class="num"><xsl:value-of select="@exit"/></td>
                    <td class="num"><xsl:value-of select="@wall-clock"/></td>
                    <td class="num"><xsl:value-of select="@turns"/></td>
                    <td class="num"><xsl:value-of select="@input"/></td>
                    <td class="num"><xsl:value-of select="@cached-input"/></td>
                    <td class="num"><xsl:value-of select="@cache-creation"/></td>
                    <td class="num"><xsl:value-of select="@output"/></td>
                  </tr>
                </xsl:for-each>
              </tbody>
            </table>
          </div>
        </xsl:otherwise>
      </xsl:choose>
    </section>
  </xsl:template>

  <xsl:template name="item">
    <article id="item" class="item-page">
      <!-- Ledger #5265: the token this card answers to, and the one it was drawn at, so
           web/gonk.js redraws it live from /l/{ledger}/item/{id}/card. -->
      <xsl:if test="@ledger != ''">
        <xsl:attribute name="data-rev-src">/l/<xsl:value-of select="@ledger"/>/rev</xsl:attribute>
      </xsl:if>
      <xsl:if test="@rev-at != ''">
        <xsl:attribute name="data-rev-at"><xsl:value-of select="@rev-at"/></xsl:attribute>
      </xsl:if>
      <!-- Rework 2: what the card shows, hashed without the token (src/web.rs::with_card_digest),
           so only a change to THIS item redraws it or says anything. -->
      <xsl:if test="@digest != ''">
        <xsl:attribute name="data-digest"><xsl:value-of select="@digest"/></xsl:attribute>
      </xsl:if>
      <xsl:apply-templates select="view:flash"/>
      <xsl:apply-templates select="rdf:RDF/ledger:Item" mode="card"/>
      <xsl:if test="view:link-group or view:unavailable-link">
        <section class="panel links" aria-labelledby="links-title">
          <h2 id="links-title">Links</h2>
          <xsl:apply-templates select="view:link-group"/>
          <xsl:if test="view:unavailable-link">
            <ul class="plain"><xsl:apply-templates select="view:unavailable-link/rdf:RDF/view:Link"/></ul>
          </xsl:if>
        </section>
      </xsl:if>
      <!-- Ledger #3217: what links TO this item, in any ledger (src/web.rs::inbound_links),
           grouped as the Links panel is; a linker the viewer cannot read is its IRI alone. -->
      <xsl:if test="view:inbound">
        <section class="panel links inbound" aria-labelledby="inbound-title">
          <h2 id="inbound-title">Linked to this</h2>
          <p class="note">Items that link to this one, from any ledger. One you cannot read is shown only as its IRI.</p>
          <xsl:apply-templates select="view:inbound/view:link-group"/>
          <xsl:if test="view:inbound/view:unavailable-link">
            <ul class="plain"><xsl:apply-templates select="view:inbound/view:unavailable-link/rdf:RDF/view:Link"/></ul>
          </xsl:if>
        </section>
      </xsl:if>
      <!-- The inbound parent edges (ledger #1501): src/web.rs::enrich_children. -->
      <xsl:if test="count(rdf:RDF/view:Child) &gt; 0">
        <section class="panel children" aria-labelledby="children-title">
          <h2 id="children-title">Children</h2>
          <ul class="plain">
            <xsl:apply-templates select="rdf:RDF/view:Child">
              <xsl:sort select="view:order"/>
            </xsl:apply-templates>
          </ul>
        </section>
      </xsl:if>
      <!-- Ledger #3024: the item's agent sessions, raw, as the ledger's item:{id}:sessions face
           holds them (src/web.rs::item_sessions). Nothing totaled or priced; a field the
           harness did not report reads "not reported", never 0. -->
      <xsl:apply-templates select="view:sessions"/>
      <section class="panel comments" aria-labelledby="comments-title">
        <h2 id="comments-title">Comments</h2>
        <xsl:if test="count(rdf:RDF/ledger:Comment) = 0"><p class="empty">No comments yet.</p></xsl:if>
        <!-- Ledger #3379: oldest or newest first, gonk's own control. Plain links work with no
             script (`comments=newest`, src/web.rs::comment_order); web/gonk.js turns them into an
             in-place switch and remembers the choice in this browser. -->
        <xsl:if test="count(rdf:RDF/ledger:Comment) &gt; 1">
          <nav id="comment-order" class="comment-order" aria-label="Comment order">
            <span class="comment-order-label">Show</span>
            <xsl:value-of select="' '"/>
            <a href="?comments=oldest" data-order="oldest">
              <xsl:if test="not(@comments = 'newest')"><xsl:attribute name="aria-current">true</xsl:attribute></xsl:if>
              <xsl:text>oldest first</xsl:text>
            </a>
            <xsl:text> · </xsl:text>
            <a href="?comments=newest" data-order="newest">
              <xsl:if test="@comments = 'newest'"><xsl:attribute name="aria-current">true</xsl:attribute></xsl:if>
              <xsl:text>newest first</xsl:text>
            </a>
          </nav>
        </xsl:if>
        <xsl:if test="count(rdf:RDF/ledger:Comment) &gt; 0">
          <ol class="plain comment-list">
            <xsl:attribute name="data-order"><xsl:choose><xsl:when test="@comments = 'newest'">newest</xsl:when><xsl:otherwise>oldest</xsl:otherwise></xsl:choose></xsl:attribute>
            <xsl:choose>
              <xsl:when test="@comments = 'newest'">
                <xsl:apply-templates select="rdf:RDF/ledger:Comment">
                  <xsl:sort select="dcterms:created" order="descending"/>
                </xsl:apply-templates>
              </xsl:when>
              <xsl:otherwise>
                <xsl:apply-templates select="rdf:RDF/ledger:Comment">
                  <xsl:sort select="dcterms:created"/>
                </xsl:apply-templates>
              </xsl:otherwise>
            </xsl:choose>
          </ol>
        </xsl:if>
      </section>
      <xsl:apply-templates select="rdf:RDF/ledger:Item" mode="actions"/>
    </article>
  </xsl:template>

  <xsl:template match="ledger:Item" mode="card">
    <header class="item-head">
      <p class="crumbs">
        <a><xsl:attribute name="href"><xsl:value-of select="view:ledgerHref"/></xsl:attribute><xsl:value-of select="view:ledger"/></a>
        <span class="num"><xsl:value-of select="view:localNumber"/></span>
      </p>
      <h1 class="item-title"><xsl:value-of select="dcterms:title"/></h1>
      <p class="badges"><xsl:call-template name="badges"/></p>
      <!-- A repo: label's way into its repository, present only for a root this caller may read
           (src/web.rs::enrich_repo_labels, ledger #2977). The item's page alone: a link per
           row would be another tab stop on every row of a ledger. -->
      <xsl:if test="view:browseRepo">
        <ul class="item-browse">
          <xsl:for-each select="view:browseRepo">
            <li><a><xsl:attribute name="href"><xsl:value-of select="substring-before(., ' ')"/></xsl:attribute>Browse <xsl:value-of select="substring-after(., ' ')"/></a></li>
          </xsl:for-each>
        </ul>
      </xsl:if>
    </header>
    <!-- data-linkify: src/render.rs::linkify links this text's http(s) URLs and `ledger #N`
         references after the transform (ledger #989); the value (view:linkify,
         render::ledger_refs) names the ledger they resolve in and the held ledgers a qualified
         `crew#3` may link into (ledger #3344). -->
    <!-- Or the body as Markdown (ledger #3345): src/render.rs::item_markdown's fragment,
         references already linked, so it carries no data-linkify. A body with no Markdown in it
         has no view:rendered and shows as written. -->
    <xsl:choose>
      <xsl:when test="view:rendered"><div class="body markdown as-written"><xsl:copy-of select="view:rendered/node()"/></div></xsl:when>
      <xsl:when test="ledger:body"><div class="body"><xsl:attribute name="data-linkify"><xsl:value-of select="view:linkify"/></xsl:attribute><xsl:value-of select="ledger:body"/></div></xsl:when>
    </xsl:choose>
    <dl class="meta">
      <dt>Filed</dt><dd><xsl:value-of select="view:created"/><xsl:if test="view:author"> by <xsl:value-of select="view:author"/><xsl:call-template name="author-claim"/></xsl:if></dd>
      <dt>Updated</dt><dd><xsl:value-of select="view:modified"/></dd>
      <xsl:if test="view:kind"><dt>Level</dt><dd><code><xsl:value-of select="view:kind"/></code></dd></xsl:if>
      <xsl:if test="ledger:revision"><dt>Revision</dt><dd><code><xsl:value-of select="ledger:revision"/></code></dd></xsl:if>
      <xsl:if test="ledger:purpose"><dt>Purpose</dt><dd><xsl:value-of select="ledger:purpose"/></dd></xsl:if>
      <!-- Ledger #775: the lifecycle state (no state is `filed`), and the claim's holder, its
           host-stamped kind and its lease. -->
      <dt>State</dt><dd><xsl:value-of select="view:state"/></dd>
      <xsl:if test="ledger:claimedBy">
        <dt>Claim</dt>
        <dd class="claim">
          <xsl:text>held by </xsl:text><xsl:value-of select="ledger:claimedBy"/>
          <xsl:if test="view:claimKind"><xsl:text> (</xsl:text><xsl:value-of select="view:claimKind"/><xsl:text>)</xsl:text></xsl:if>
          <xsl:choose>
            <xsl:when test="view:leaseExpires">
              <xsl:text>, leased </xsl:text><xsl:value-of select="view:lease"/>
              <xsl:text> until </xsl:text><xsl:value-of select="view:leaseExpires"/>
            </xsl:when>
            <xsl:otherwise><xsl:text>, no lease</xsl:text></xsl:otherwise>
          </xsl:choose>
        </dd>
      </xsl:if>
      <dt>IRI</dt><dd><code class="iri"><xsl:value-of select="view:iri"/></code></dd>
    </dl>
  </xsl:template>

  <xsl:template match="view:Link">
    <li>
      <span class="rel"><xsl:value-of select="view:rel"/></span>
      <xsl:choose>
        <xsl:when test="view:href">
          <a class="iri"><xsl:attribute name="href"><xsl:value-of select="view:href"/></xsl:attribute><xsl:value-of select="view:text"/></a>
        </xsl:when>
        <xsl:otherwise><code class="iri"><xsl:value-of select="view:text"/></code></xsl:otherwise>
      </xsl:choose>
      <xsl:if test="view:canUnlink = 'true'">
        <form data-ui-write="" class="inline" method="post" action="/act" hx-post="/act" hx-target="#item" hx-swap="outerHTML">
          <input type="hidden" name="_action" value="link"/>
          <input type="hidden" name="_verb" value="Delete"/>
          <input type="hidden" name="_then" value="card"/>
          <input type="hidden" name="_ledger"><xsl:attribute name="value"><xsl:value-of select="view:ledger"/></xsl:attribute></input>
          <input type="hidden" name="_id"><xsl:attribute name="value"><xsl:value-of select="view:id"/></xsl:attribute></input>
          <input type="hidden" name="item"><xsl:attribute name="value"><xsl:value-of select="view:item"/></xsl:attribute></input>
          <input type="hidden" name="content"><xsl:attribute name="value"><xsl:value-of select="view:target"/></xsl:attribute></input>
          <input type="hidden" name="type"><xsl:attribute name="value"><xsl:value-of select="view:rel"/></xsl:attribute></input>
          <button type="submit" class="quiet small">Unlink</button>
        </form>
      </xsl:if>
    </li>
  </xsl:template>

  <xsl:template match="view:Child">
    <li><a><xsl:attribute name="href"><xsl:value-of select="view:href"/></xsl:attribute><xsl:value-of select="view:text"/></a></li>
  </xsl:template>

  <xsl:template match="ledger:Comment">
    <li class="comment">
      <p class="comment-meta">
        <xsl:value-of select="view:created"/>
        <xsl:text> · </xsl:text>
        <xsl:choose>
          <xsl:when test="view:author"><xsl:value-of select="view:author"/><xsl:call-template name="author-claim"/></xsl:when>
          <xsl:otherwise>unattributed</xsl:otherwise>
        </xsl:choose>
      </p>
      <xsl:choose>
        <xsl:when test="view:rendered"><div class="body markdown as-written"><xsl:copy-of select="view:rendered/node()"/></div></xsl:when>
        <xsl:otherwise><div class="body"><xsl:attribute name="data-linkify"><xsl:value-of select="view:linkify"/></xsl:attribute><xsl:value-of select="ledger:body"/></div></xsl:otherwise>
      </xsl:choose>
      <!-- Ledger #5265: a question's state in the ledger's own words, and, only while it waits
           and the reader may answer, one form per question (src/web.rs::enrich_questions). -->
      <xsl:if test="view:questionSays">
        <p class="question-state"><xsl:value-of select="view:questionSays"/></p>
      </xsl:if>
      <xsl:if test="view:canAnswer = 'true'">
        <form data-ui-write="" class="stack answer" method="post" action="/act" hx-post="/act" hx-target="#item" hx-swap="outerHTML">
          <input type="hidden" name="_action" value="note"/>
          <input type="hidden" name="_verb" value="Sink"/>
          <input type="hidden" name="_then" value="card"/>
          <input type="hidden" name="_ledger"><xsl:attribute name="value"><xsl:value-of select="view:ledger"/></xsl:attribute></input>
          <input type="hidden" name="_id"><xsl:attribute name="value"><xsl:value-of select="view:id"/></xsl:attribute></input>
          <input type="hidden" name="item"><xsl:attribute name="value"><xsl:value-of select="view:item"/></xsl:attribute></input>
          <input type="hidden" name="epoch"><xsl:attribute name="value"><xsl:value-of select="view:questionEpoch"/></xsl:attribute></input>
          <input type="hidden" name="answers"><xsl:attribute name="value"><xsl:value-of select="view:iri"/></xsl:attribute></input>
          <label><xsl:attribute name="for"><xsl:value-of select="view:questionId"/></xsl:attribute>Your answer to this question</label>
          <textarea name="content" rows="3" required="required"><xsl:attribute name="id"><xsl:value-of select="view:questionId"/></xsl:attribute></textarea>
          <button type="submit">Answer</button>
        </form>
      </xsl:if>
    </li>
  </xsl:template>

  <!-- Everything this caller may do to the item: offered only when the grant allows it. -->
  <xsl:template match="ledger:Item" mode="actions">
    <xsl:if test="view:canWrite = 'true'">
      <section class="panel actions" aria-labelledby="act-title">
        <h2 id="act-title">Work on it</h2>
        <!-- Ledger #5488: a write the ledger refused because the item changed since this page
             was drawn. One sentence: what changed, who did it, and that nothing was written. It
             is announced and takes the focus; the refused form below holds what was sent and
             names, on its button, what going ahead will do. Text, never color alone. -->
        <xsl:if test="view:refusal">
          <p id="write-refused" class="problem write-refused" role="alert" tabindex="-1" autofocus="autofocus">
            <strong>Not done: </strong><xsl:value-of select="view:refusal"/>
          </p>
        </xsl:if>

        <form data-ui-write="" class="stack" method="post" action="/act" hx-post="/act" hx-target="#item" hx-swap="outerHTML">
          <xsl:call-template name="hidden"><xsl:with-param name="action" select="'comment'"/></xsl:call-template>
          <label for="comment-content">Comment</label>
          <textarea id="comment-content" name="content" rows="3" required="required"></textarea>
          <button type="submit">Comment</button>
        </form>

        <div class="row wrap">
          <xsl:choose>
            <xsl:when test="view:status = 'open'">
              <form data-ui-write="" class="row" method="post" action="/act" hx-post="/act" hx-target="#item" hx-swap="outerHTML">
                <xsl:if test="view:refusedAction = 'close'"><xsl:attribute name="data-refused">true</xsl:attribute></xsl:if>
                <xsl:call-template name="hidden"><xsl:with-param name="action" select="'close'"/></xsl:call-template>
                <xsl:call-template name="guard"><xsl:with-param name="claim" select="'true'"/></xsl:call-template>
                <!-- The words are urn:iki:ledger:close's own `reason` set, in contract order
                     (ledger #505, src/web.rs::enrich_close_reasons): this file spells none. A
                     refused close draws its word back chosen (`view:closeReasonKept`). -->
                <xsl:if test="view:closeReason or view:closeReasonKept">
                  <label for="close-reason">Close as</label>
                  <select id="close-reason" name="reason">
                    <xsl:apply-templates select="view:closeReason | view:closeReasonKept"><xsl:sort select="."/></xsl:apply-templates>
                  </select>
                </xsl:if>
                <xsl:call-template name="go-ahead"><xsl:with-param name="action" select="'close'"/><xsl:with-param name="words" select="'Close'"/></xsl:call-template>
              </form>
            </xsl:when>
            <xsl:otherwise>
              <form data-ui-write="" class="row" method="post" action="/act" hx-post="/act" hx-target="#item" hx-swap="outerHTML">
                <xsl:if test="view:refusedAction = 'reopen'"><xsl:attribute name="data-refused">true</xsl:attribute></xsl:if>
                <xsl:call-template name="hidden"><xsl:with-param name="action" select="'reopen'"/></xsl:call-template>
                <xsl:call-template name="guard"/>
                <xsl:call-template name="go-ahead"><xsl:with-param name="action" select="'reopen'"/><xsl:with-param name="words" select="'Reopen'"/></xsl:call-template>
              </form>
            </xsl:otherwise>
          </xsl:choose>

          <xsl:choose>
            <xsl:when test="ledger:claimedBy">
              <form data-ui-write="" class="row" method="post" action="/act" hx-post="/act" hx-target="#item" hx-swap="outerHTML">
                <xsl:call-template name="hidden"><xsl:with-param name="action" select="'claim'"/><xsl:with-param name="verb" select="'Delete'"/></xsl:call-template>
                <button type="submit" class="quiet">Release claim</button>
              </form>
            </xsl:when>
            <xsl:otherwise>
              <form data-ui-write="" class="row" method="post" action="/act" hx-post="/act" hx-target="#item" hx-swap="outerHTML">
                <xsl:call-template name="hidden"><xsl:with-param name="action" select="'claim'"/></xsl:call-template>
                <label for="claim-holder">Claim for</label>
                <input id="claim-holder" type="text" name="content" required="required" autocomplete="off"/>
                <label for="claim-lease">for</label>
                <input id="claim-lease" type="text" name="lease" size="6" placeholder="30m" autocomplete="off" aria-describedby="claim-lease-help"/>
                <span id="claim-lease-help" class="sr-only">Optional lease: 90s, 30m, 2h or 1d. An expired lease is not freed; it is taken over.</span>
                <button type="submit" class="quiet">Claim</button>
              </form>
            </xsl:otherwise>
          </xsl:choose>

          <form data-ui-write="" class="row" method="post" action="/act" hx-post="/act" hx-target="#item" hx-swap="outerHTML">
            <xsl:choose>
              <xsl:when test="view:deferred = 'true'">
                <xsl:call-template name="hidden"><xsl:with-param name="action" select="'defer'"/><xsl:with-param name="verb" select="'Delete'"/></xsl:call-template>
                <button type="submit" class="quiet">Resume</button>
              </xsl:when>
              <xsl:otherwise>
                <xsl:call-template name="hidden"><xsl:with-param name="action" select="'defer'"/></xsl:call-template>
                <button type="submit" class="quiet">Defer</button>
              </xsl:otherwise>
            </xsl:choose>
          </form>
        </div>

        <!-- Rework 2 of ledger #5265: named, so web/gonk.js keeps it open across a redraw. -->
        <details id="item-edit">
          <xsl:if test="view:refusedAction = 'item'"><xsl:attribute name="open">open</xsl:attribute></xsl:if>
          <summary>Edit title, body and priority</summary>
          <form data-ui-write="" class="stack" method="post" action="/act" hx-post="/act" hx-target="#item" hx-swap="outerHTML">
            <xsl:if test="view:refusedAction = 'item'"><xsl:attribute name="data-refused">true</xsl:attribute></xsl:if>
            <xsl:call-template name="guard"/>
            <input type="hidden" name="_action" value="item"/>
            <input type="hidden" name="_then" value="card"/>
            <input type="hidden" name="_ledger"><xsl:attribute name="value"><xsl:value-of select="view:ledger"/></xsl:attribute></input>
            <input type="hidden" name="_id"><xsl:attribute name="value"><xsl:value-of select="view:id"/></xsl:attribute></input>
            <label for="edit-content">Title, blank line, body</label>
            <!-- A refused edit draws back the text and priority its person sent (ledger #5488);
                 the card above shows the newer text. -->
            <textarea id="edit-content" name="content" rows="6" required="required"><xsl:choose><xsl:when test="view:refusedAction = 'item' and view:keptContent"><xsl:value-of select="view:keptContent"/></xsl:when><xsl:otherwise><xsl:value-of select="view:content"/></xsl:otherwise></xsl:choose></textarea>
            <label for="edit-priority">Priority</label>
            <select id="edit-priority" name="priority">
              <option value="">unchanged</option>
              <option value="0"><xsl:if test="view:keptPriority = '0'"><xsl:attribute name="selected">selected</xsl:attribute></xsl:if>0 highest</option>
              <option value="1"><xsl:if test="view:keptPriority = '1'"><xsl:attribute name="selected">selected</xsl:attribute></xsl:if>1</option>
              <option value="2"><xsl:if test="view:keptPriority = '2'"><xsl:attribute name="selected">selected</xsl:attribute></xsl:if>2</option>
              <option value="3"><xsl:if test="view:keptPriority = '3'"><xsl:attribute name="selected">selected</xsl:attribute></xsl:if>3</option>
              <option value="4"><xsl:if test="view:keptPriority = '4'"><xsl:attribute name="selected">selected</xsl:attribute></xsl:if>4 lowest</option>
            </select>
            <xsl:call-template name="go-ahead"><xsl:with-param name="action" select="'item'"/><xsl:with-param name="words" select="'Save'"/></xsl:call-template>
          </form>
        </details>

        <div class="row wrap">
          <form data-ui-write="" class="row" method="post" action="/act" hx-post="/act" hx-target="#item" hx-swap="outerHTML">
            <xsl:call-template name="hidden"><xsl:with-param name="action" select="'label'"/></xsl:call-template>
            <label for="label-add">Label</label>
            <input id="label-add" type="text" name="content" required="required" autocomplete="off"/>
            <button type="submit" class="quiet">Add</button>
          </form>
          <form data-ui-write="" class="row" method="post" action="/act" hx-post="/act" hx-target="#item" hx-swap="outerHTML">
            <xsl:call-template name="hidden"><xsl:with-param name="action" select="'label'"/><xsl:with-param name="verb" select="'Delete'"/></xsl:call-template>
            <label for="label-remove">Remove label</label>
            <input id="label-remove" type="text" name="content" required="required" autocomplete="off"/>
            <button type="submit" class="quiet">Remove</button>
          </form>
          <form data-ui-write="" class="row" method="post" action="/act" hx-post="/act" hx-target="#item" hx-swap="outerHTML">
            <xsl:call-template name="hidden"><xsl:with-param name="action" select="'link'"/></xsl:call-template>
            <label for="link-type">Link</label>
            <select id="link-type" name="type">
              <option value="related">related to</option>
              <option value="blocks">blocks</option>
              <option value="parent">has parent</option>
            </select>
            <input type="text" name="content" required="required" placeholder="#12" aria-label="Linked item" autocomplete="off"/>
            <button type="submit" class="quiet">Link</button>
          </form>
        </div>
      </section>
    </xsl:if>

    <xsl:if test="view:canDelete = 'true'">
      <section class="panel danger" aria-labelledby="delete-title">
        <h2 id="delete-title">Delete</h2>
        <p>Moves the item, its comments and the links pointing at it into this ledger's graveyard graph, and leaves a tombstone. Recoverable by hand; it leaves every listing now.</p>
        <form data-ui-write="" class="row" method="post" action="/act" hx-post="/act" hx-target="#item" hx-swap="outerHTML">
          <xsl:attribute name="hx-confirm">Delete <xsl:value-of select="view:short"/>? It can be recovered from the graveyard graph.</xsl:attribute>
          <input type="hidden" name="_action" value="item"/>
          <input type="hidden" name="_verb" value="Delete"/>
          <input type="hidden" name="_then" value="gone"/>
          <input type="hidden" name="_ledger"><xsl:attribute name="value"><xsl:value-of select="view:ledger"/></xsl:attribute></input>
          <input type="hidden" name="_id"><xsl:attribute name="value"><xsl:value-of select="view:id"/></xsl:attribute></input>
          <label for="delete-reason">Reason</label>
          <input id="delete-reason" type="text" name="reason" autocomplete="off"/>
          <button type="submit" class="danger">Delete</button>
        </form>
      </section>
    </xsl:if>

    <xsl:if test="view:canPurge = 'true'">
      <section class="panel danger purge" aria-labelledby="purge-title">
        <h2 id="purge-title">Purge</h2>
        <p>Destroys the content in both the live graph and the graveyard. Only a tombstone remains: the number, the time, the reason, the quad count and a hash of what was destroyed. This is not the same act as Delete and cannot be undone.</p>
        <form data-ui-write="" class="row" method="post" action="/act" hx-post="/act" hx-target="#item" hx-swap="outerHTML">
          <xsl:attribute name="hx-confirm">Purge <xsl:value-of select="view:short"/> permanently? This cannot be undone.</xsl:attribute>
          <input type="hidden" name="_action" value="purge"/>
          <input type="hidden" name="_verb" value="Delete"/>
          <input type="hidden" name="_then" value="gone"/>
          <input type="hidden" name="_ledger"><xsl:attribute name="value"><xsl:value-of select="view:ledger"/></xsl:attribute></input>
          <input type="hidden" name="content"><xsl:attribute name="value"><xsl:value-of select="view:iri"/></xsl:attribute></input>
          <label for="purge-reason">Reason</label>
          <input id="purge-reason" type="text" name="reason" autocomplete="off"/>
          <button type="submit" class="danger">Purge permanently</button>
        </form>
      </section>
    </xsl:if>
  </xsl:template>

  <!-- One close reason: `NN word`, the position first so the RDF/XML keeps the contract's
       order (src/web.rs::enrich_close_reasons); the option is the word alone. -->
  <xsl:template match="view:closeReason">
    <option>
      <xsl:attribute name="value"><xsl:value-of select="substring-after(., ' ')"/></xsl:attribute>
      <xsl:value-of select="substring-after(., ' ')"/>
    </option>
  </xsl:template>

  <!-- The close reason a refused close sent, drawn back chosen (ledger #5488). -->
  <xsl:template match="view:closeReasonKept">
    <option selected="selected">
      <xsl:attribute name="value"><xsl:value-of select="substring-after(., ' ')"/></xsl:attribute>
      <xsl:value-of select="substring-after(., ' ')"/>
    </option>
  </xsl:template>

  <!-- Ledger #5488: what the page showed, sent back by a form that replaces something, so the
       ledger refuses it when the item changed since (`if_digest`; a close also sends
       `if_claim_digest`). Context: the ledger:Item. An item the ledger gave no digest sends
       none, and an empty field is not sent at all (src/web.rs::Act). -->
  <xsl:template name="guard">
    <xsl:param name="claim" select="'false'"/>
    <input type="hidden" name="if_digest"><xsl:attribute name="value"><xsl:value-of select="view:ifDigest"/></xsl:attribute></input>
    <xsl:if test="$claim = 'true'">
      <input type="hidden" name="if_claim_digest"><xsl:attribute name="value"><xsl:value-of select="view:ifClaimDigest"/></xsl:attribute></input>
    </xsl:if>
  </xsl:template>

  <!-- A guarded form's button: its plain word, or, on the form a refusal drew back, the one
       deliberate step that goes ahead with the new digests, naming what it will do and
       described by the refusal's sentence (ledger #5488). Context: the ledger:Item. -->
  <xsl:template name="go-ahead">
    <xsl:param name="action"/>
    <xsl:param name="words"/>
    <button type="submit">
      <xsl:choose>
        <xsl:when test="view:refusedAction = $action">
          <xsl:attribute name="aria-describedby">write-refused</xsl:attribute>
          <xsl:value-of select="view:goAhead"/>
        </xsl:when>
        <xsl:otherwise><xsl:value-of select="$words"/></xsl:otherwise>
      </xsl:choose>
    </button>
  </xsl:template>

  <!-- The hidden fields every item form carries. Context: the ledger:Item. -->
  <xsl:template name="hidden">
    <xsl:param name="action"/>
    <xsl:param name="verb" select="'Sink'"/>
    <input type="hidden" name="_action"><xsl:attribute name="value"><xsl:value-of select="$action"/></xsl:attribute></input>
    <input type="hidden" name="_verb"><xsl:attribute name="value"><xsl:value-of select="$verb"/></xsl:attribute></input>
    <input type="hidden" name="_then" value="card"/>
    <input type="hidden" name="_ledger"><xsl:attribute name="value"><xsl:value-of select="view:ledger"/></xsl:attribute></input>
    <input type="hidden" name="_id"><xsl:attribute name="value"><xsl:value-of select="view:id"/></xsl:attribute></input>
    <input type="hidden" name="item"><xsl:attribute name="value"><xsl:value-of select="view:iri"/></xsl:attribute></input>
  </xsl:template>

  <!-- Ledger #3238: where one name resolves. The name is text; the target is a link. -->
  <xsl:template match="view:resolution">
    <section class="panel">
      <h1>Name resolved</h1>
      <p>This name, <code class="iri"><xsl:value-of select="@iri"/></code>, resolves to <a><xsl:attribute name="href"><xsl:value-of select="@target"/></xsl:attribute><xsl:value-of select="@target"/></a>.</p>
    </section>
  </xsl:template>

  <!-- Ledger #4051: a search that was an item's number. The page refreshes at once to the item
       (WCAG H76, `@refresh` above); the link is for a browser that does not. -->
  <xsl:template match="view:jump">
    <section class="panel">
      <h1>Item #<xsl:value-of select="@number"/></h1>
      <p>Going to item #<xsl:value-of select="@number"/> in ledger <xsl:value-of select="@ledger"/>: <a><xsl:attribute name="href"><xsl:value-of select="@target"/></xsl:attribute><xsl:value-of select="@item-title"/></a>.</p>
    </section>
  </xsl:template>

  <xsl:template name="gone">
    <article id="item" class="item-page">
      <xsl:apply-templates select="view:flash"/>
      <p><a><xsl:attribute name="href"><xsl:value-of select="@page-url"/></xsl:attribute>Back to <xsl:value-of select="@ledger"/></a></p>
    </article>
  </xsl:template>

  <!-- ============================================================ SPARQL -->

  <xsl:template name="sparql">
    <section id="sparql" class="sparql">
      <h1>SPARQL</h1>
      <!-- ★ The limit belongs to THIS PAGE, not to the endpoint (#401). Since ikigai-store
           0.2.5 a scoped read takes a SET of graphs, so the paragraph that read as "the
           endpoint can only do one" was true of every sentence and false as a whole — a
           reader concluded the ledger↔browse join was impossible, which it is not. Keep the
           two halves apart: what this box sends, and what the endpoint accepts. -->
      <p class="hint">Read-only. <strong>This page</strong> runs your query over one ledger's graph, as its whole dataset, under your grant. The endpoint behind it — <code>urn:iki:store:graph-select</code> (or <code>-ask</code>, <code>-construct</code>, <code>-describe</code>) — accepts <em>several</em> graphs in one read, so a caller holding a read token for each can join across them; this page has no graph selector yet. <code>FROM</code> and <code>FROM NAMED</code> are refused either way: the named graphs already are the dataset, and nothing outside them is visible.</p>
      <!--
        The sample queries. A button REPLACES the textarea's contents and runs nothing: the
        person presses Run, so an edit is never lost to a surprise execution. Each query
        travels as the TEXT of a view:sample (never an attribute — an XML parser normalizes
        newlines in attribute values away, and a SPARQL query is nothing without them),
        rendered into a hidden <pre> that web/gonk.js reads by id.
      -->
      <div class="samples" role="group" aria-label="Sample queries">
        <xsl:apply-templates select="view:sample"/>
      </div>
      <p class="hint"><xsl:value-of select="view:hint"/></p>
      <xsl:apply-templates select="view:cross-graph"/>
      <div id="sample-queries" hidden="hidden"><xsl:apply-templates select="view:sample" mode="text"/></div>
      <form class="panel stack" method="get" action="/sparql" hx-get="/sparql/results" hx-target="#results" hx-swap="innerHTML">
        <div class="row">
          <label for="q-ledger">Ledger</label>
          <select id="q-ledger" name="ledger">
            <xsl:apply-templates select="view:ledger" mode="option"/>
          </select>
        </div>
        <label for="q">Query</label>
        <textarea id="q" name="query" rows="12" spellcheck="false" class="mono"><xsl:value-of select="view:query"/></textarea>
        <button type="submit">Run</button>
      </form>
      <div id="results" class="results">
        <xsl:apply-templates select="view:results"/>
      </div>
    </section>
  </xsl:template>

  <!-- A sample button is a TOGGLE, not a link: `aria-pressed` says whether the editor holds
       this sample's query. The server renders every one as `false` — a freshly served page
       holds the default query, never a sample — and web/gonk.js moves the `true` on a click
       and clears it on the first keystroke in the editor (#370). -->
  <xsl:template match="view:sample">
    <button type="button" class="sample quiet small" aria-pressed="false">
      <xsl:attribute name="data-query"><xsl:value-of select="@id"/></xsl:attribute>
      <xsl:value-of select="@label"/>
    </button>
  </xsl:template>

  <xsl:template match="view:sample" mode="text">
    <pre class="sample-text"><xsl:attribute name="id"><xsl:value-of select="@id"/></xsl:attribute><xsl:value-of select="."/></pre>
  </xsl:template>

  <!-- ★ The cross-graph example: SHOWN, never loadable. It is a `details` (the same idiom the
       item form already uses) and NOT a `.sample` button — no `data-query`, no id under
       `#sample-queries` — because web/gonk.js loads a sample by looking its `data-query` up as
       an element id, and this page sends ONE graph: a multi-graph query run from the box would
       come back empty and present a working capability as a broken feature. See
       web::CROSS_GRAPH. -->
  <xsl:template match="view:cross-graph">
    <details class="cross-graph">
      <summary>Joining two graphs — a query for the endpoint, not for this box</summary>
      <p class="hint"><xsl:value-of select="@why"/></p>
      <pre class="mono cross-graph-text" tabindex="0"><xsl:value-of select="."/></pre>
    </details>
  </xsl:template>

  <xsl:template match="view:results">
    <xsl:apply-templates select="view:error"/>
    <xsl:if test="@summary"><p class="result-meta"><xsl:value-of select="@summary"/></p></xsl:if>
    <!-- The prefix legend: once per result set, as TEXT, so a shortened IRI is reachable
         without a tooltip. Each used binding comes from the render rules. -->
    <xsl:for-each select="view:prefix"><p class="result-meta legend"><xsl:value-of select="."/></p></xsl:for-each>
    <xsl:apply-templates select="view:table"/>
    <xsl:if test="view:boolean"><p class="boolean"><xsl:value-of select="view:boolean"/></p></xsl:if>
    <xsl:if test="view:graph"><pre class="mono graph"><xsl:value-of select="view:graph"/></pre></xsl:if>
  </xsl:template>

  <xsl:template match="view:error">
    <p class="flash error" role="alert"><xsl:value-of select="."/></p>
  </xsl:template>

  <xsl:template match="view:table">
    <div class="table-wrap">
      <table>
        <thead>
          <tr><xsl:for-each select="view:col"><th scope="col"><xsl:value-of select="."/></th></xsl:for-each></tr>
        </thead>
        <tbody>
          <xsl:for-each select="view:row">
            <tr>
              <xsl:for-each select="view:cell">
                <td><xsl:attribute name="class"><xsl:value-of select="@kind"/></xsl:attribute><xsl:if test="@title"><xsl:attribute name="title"><xsl:value-of select="@title"/></xsl:attribute></xsl:if><xsl:choose><xsl:when test="@href"><a><xsl:attribute name="href"><xsl:value-of select="@href"/></xsl:attribute><xsl:attribute name="aria-label"><xsl:value-of select="@label"/></xsl:attribute><xsl:attribute name="class">cell-link</xsl:attribute><xsl:attribute name="data-action"><xsl:value-of select="@action"/></xsl:attribute><xsl:value-of select="."/></a></xsl:when><xsl:otherwise><xsl:value-of select="."/></xsl:otherwise></xsl:choose></td>
              </xsl:for-each>
            </tr>
          </xsl:for-each>
        </tbody>
      </table>
    </div>
  </xsl:template>
</xsl:stylesheet>
