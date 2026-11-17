# Plugins — `/plugins`, marketplaces, and three plugin formats

A **plugin** is a folder that bundles skills, slash-command prompts, subagent
types, lifecycle hooks and MCP servers so they can be installed, switched on
and off, and removed as one thing. Three ecosystems define one, and alter-zero
loads all three:

| Format | Manifest | Where it comes from |
| --- | --- | --- |
| **Agent Plugins** | `plugin.json` at the root, `$schema` = `https://agent-plugins.org/schemas/1.0.0/plugin.schema.json` | the vendor-neutral standard at [agent-plugins.org](https://agent-plugins.org/) |
| **Codex** | `.codex-plugin/plugin.json` | OpenAI Codex CLI (`openai/plugins` is its curated marketplace) |
| **Claude Code** | `.claude-plugin/plugin.json` — optional | Claude Code (`anthropics/claude-plugins-official` is its directory) |
| *Cursor* | `.cursor-plugin/plugin.json` | read with the Codex/Claude parser, the way Codex does |
| *Folder* | none | a Claude Code plugin may omit its manifest; its folders are the plugin |

Plugins reach a machine through **marketplaces**: a git repository or a local
folder holding a catalog (`.claude-plugin/marketplace.json` or Codex's
`.agents/plugins/marketplace.json` — the same shape, see *Marketplaces*). The
`/plugins` page browses every marketplace's catalog, installs and removes
plugins, turns them on and off, and adds, updates and removes marketplaces.

```
────────────────────────────────────────────────────────────────────────────────
  Plugins
  Browse plugins from your marketplaces · 2 installed · 43 listed

   All   Installed 2   claude-plugins-official   acme-tools   + Add

  ❯

  → code-review        ✔ enabled      claude-plugins-official · Automated cod…
    commit-commands    ◯ disabled     claude-plugins-official · Git commit, p…
    feature-dev        + available    claude-plugins-official · Feature devel…
    security-guidance  + available    claude-plugins-official · Security remi…
    (1/43)

    code-review@claude-plugins-official · v1.0.0 · Anthropic
    Automated code review for pull requests using multiple specialized agents
    with confidence-based scoring.

  ←/→ tabs · enter details · space on/off · esc close
────────────────────────────────────────────────────────────────────────────────
```

The shape is Codex's `/plugins` popup — a tab per marketplace between `All` /
`Installed` and `+ Add`, a search line, a row per plugin, a detail page with
numbered actions — drawn in this app's picker family (the `/skills` page's
frame, `❯` search line, `✔`/`◯` status marks, `(n/total)` counter and
description under the list).

## What a plugin is made of

### Which manifest is read

Codex's discovery order, which is the superset (`plugins::manifest::detect`):

1. **`<root>/plugin.json` whose `$schema` starts with
   `https://agent-plugins.org/schemas/`** — Agent Plugins. Version `1.0.0` is
   supported; any other version under that prefix is refused by name
   (`unsupported Agent Plugins schema …`). A root `plugin.json` without such a
   `$schema` (an npm-style file, say) is not a manifest and the walk goes on.
2. `.codex-plugin/plugin.json`, then `.claude-plugin/plugin.json`, then
   `.cursor-plugin/plugin.json` — one lenient parser for the three (unknown
   keys ignored), since their fields overlap and the differences are
   additive.
3. **No manifest** — a Claude Code plugin with at least one component folder
   (`skills/`, `commands/`, `agents/`, `hooks/hooks.json`, `.mcp.json`, or a
   root `SKILL.md`). Its name is the marketplace entry's, else the folder's,
   and the marketplace entry stands in for the manifest (an entry may name
   the component paths a manifest would).

A manifest that is a link or not a regular file, or that resolves outside the
plugin, is refused: every file the loader reads must stay inside the plugin
root (the Agent Plugins containment rule, applied to all three formats).

**Agent Plugins is strict, the others are lenient.** The standard's
`plugin.json` is a closed object: `$schema` and `name` are required, `name`
is `[a-z0-9.-]`, 1–64 characters, alphanumeric at both ends with no `--` or
`..`; an unknown top-level field is reported and ignored, and any other
violation (a wrong type, an explicit `null`, a bad `author`) refuses the
plugin. The Codex/Claude manifest takes `name` (else the folder's name),
`version`, `description`, `displayName`, `author` (object or string),
`homepage`, `repository`, `license`, `keywords`, `interface` (Codex's display
block: `displayName`, `shortDescription`, `longDescription`,
`developerName`, `category`) and the component path fields below; a
malformed optional field is a warning, never a refusal.

### Components

| Component | Default location | Manifest field (Codex/Claude) | How it reaches the session | Name |
| --- | --- | --- | --- | --- |
| Skills | `skills/<name>/SKILL.md`; a root `SKILL.md` with nothing else is one skill | `skills` — a path or paths, **added to** `skills/` | the `Skill` tool's listing, `$` mentions, `/skills` | `plugin:skill` |
| Commands | `commands/**/*.md` | `commands` — **replaces** `commands/` | loaded as skills (Claude Code merged the two) | `plugin:command`, a subfolder adding a segment |
| Agents | `agents/**/*.md` | `agents` — **replaces** `agents/` | the `agent` tool's `subagent_type` roster | `plugin:agent` |
| Hooks | `hooks/hooks.json` | `hooks` — a path, paths, or inline object, **merged with** `hooks/hooks.json` | the lifecycle hooks, once trusted | — |
| MCP servers | `.mcp.json` (`mcpServers` wrapper optional); Agent Plugins: `mcp.json` | `mcpServers` — a path or an inline map, **merged** (a later name wins) | the MCP manager, once approved | `plugin:<plugin>:<server>` |

An Agent Plugins plugin has fixed locations (`skills/<name>/SKILL.md`, one
level deep, and `mcp.json`) and no manifest paths, which is the standard's
rule; its `mcp.json` carries its own `$schema` and states every server's
`type` (`stdio`, `streamable-http`, `sse`).

A command's frontmatter is optional (its description falls back to the
body's first line), and two commands in one folder are two skills: the
`Skill` tool loads a command by its **file**, where a skill is loaded by its
folder (`skills::load_identity`).

**Names are namespaced by the plugin's manifest `name`, Claude Code's way.**
`code-review:review` can never collide with a standalone `review` skill, so
installing a plugin never shadows something the user wrote, and a skill the
model saw listed is the skill it loads. An MCP server is registered as
`plugin:<plugin>:<server>`, which the tool-name rule normalizes to
`mcp__plugin_<plugin>_<server>__<tool>` — exactly the wire name a Claude Code
plugin's agents and hook matchers are written against. **Only one plugin of
a name loads** — the first in id order (`PluginSet::load`): a second
(`lint@acme` beside `lint@other`) would list every skill twice and run its
hooks and servers under the same names, so it contributes nothing at all,
and the page shows it as an `error` saying whose the name is.

**Placeholders.** `${CLAUDE_PLUGIN_ROOT}` and `${PLUGIN_ROOT}` become the
plugin's absolute root, `${CLAUDE_PLUGIN_DATA}` and `${PLUGIN_DATA}` its data
directory, wherever a plugin names a path: hook commands, MCP `command`,
`args`, `env` values (and, for the lenient formats, `url` and `headers`), and
skill and command bodies — one pass, so a value that itself contains a
placeholder is never expanded twice. The same four are **exported** to every
hook and stdio MCP process the plugin starts, set last so a plugin cannot
redirect them. An Agent Plugins `./bin/server` command resolves against the
plugin root. The data directory is
`{config_home}/plugins/data/<plugin>-<marketplace>/`, created on first
install and kept across updates and uninstalls (a plugin root changes on
update; its data must not, and a reinstall picks up where it was).

Everything else in a plugin — LSP servers, output styles, themes, monitors,
`bin/`, `userConfig` options, the Agent Plugins 1.1 draft's `hooks.json` —
is ignored, and the detail page says nothing about it rather than promising
a component that will not run.

## Marketplaces

A marketplace is a **root folder** holding one catalog, the first of:

1. `.agents/plugins/marketplace.json` (Codex)
2. `.claude-plugin/marketplace.json` (Claude Code)
3. `.cursor-plugin/marketplace.json`

The catalog is the same shape in all three (`plugins::marketplace`):
`name` (required — the `@marketplace` half of every plugin id), an optional
`description`/`metadata.description`, `owner`, Codex's
`interface.displayName` (the tab's label), Claude's `metadata.pluginRoot`,
and `plugins`, each entry `name` + `source` plus any manifest field
(`description`, `version`, `author`, `category`, `homepage`, `keywords`,
`displayName`, and the component fields — an entry *is* the manifest of a
plugin that ships none). Unknown keys are ignored; an invalid entry is
dropped with a reason and costs only itself. Entries are decoded one at a
time from borrowed slices of the file, so a large catalog never becomes a
`Value` tree (`docs/memory.md`).

A plugin's **source** is one of:

| Source | Example | Installed by |
| --- | --- | --- |
| relative path | `"./plugins/linter"`, `"."`, or a bare name under `metadata.pluginRoot` | reading the marketplace's own copy |
| `local` (Codex) | `{"source": "local", "path": "./plugins/linter"}` | the same |
| `github` (Claude) | `{"source": "github", "repo": "acme/linter", "ref"?, "sha"?}` | a shallow `git clone` |
| `url` | `{"source": "url", "url": "https://…/linter.git", "ref"?, "sha"?, "path"?}` | a shallow `git clone` |
| `git-subdir` | `{"source": "git-subdir", "url": "acme/tools", "path": "plugins/linter", "ref"?, "sha"?}` | a sparse, shallow `git clone` of one folder |
| `npm`, `archive`, `command` | — | **not supported**: listed, and the detail page says why it cannot install |

### Adding one

The `+ Add` tab takes a source — typed on its search line, or picked from the
suggestions under it:

- **`owner/repo`** (`#ref` or `@ref` optional) — a GitHub repository;
- **a git URL** — `https://…`, `ssh://…`, `git@host:path` (`#ref` optional);
- **a local folder** — absolute, `./…`, `../…` or `~/…`, or the catalog file
  itself.

The suggestions are the two public catalogs the formats come from,
`anthropics/claude-plugins-official` and `openai/plugins`, so the page is one
Enter away from something to browse; one already added reads `✔ added as
{name}`.

A git marketplace is shallow-cloned into
`{config_home}/plugins/marketplaces/<name>/` (cloned to a staging folder
first, renamed into place once its catalog parses, so a failed add leaves
nothing behind); a local one is read where it is. The marketplace's name is
always its catalog's `name`, never the user's input; the same source added
twice is `already added`, and a second marketplace claiming a name already
taken is refused. Names are Claude Code's grammar (`[A-Za-z0-9._-]`,
alphanumeric first, no `..`), and the names Claude Code and Codex reserve for
their own catalogs are refused unless the source is the owner's GitHub
organisation — a catalog calling itself `claude-plugins-official` from
anywhere else is an impersonation.

**Updating** (Ctrl+U on a git marketplace's tab) fetches the ref it was added
at and resets the clone to it, then reinstalls every plugin installed from
it, since a plugin copied from an old catalog would otherwise never move; a
plugin that was off stays off. On a local marketplace's tab Ctrl+U explains
that a folder is always current. **Removing** (Ctrl+R on an added
marketplace's tab) asks first, naming the plugins it will uninstall with it
— a plugin whose catalog is gone can no longer be updated, and keeping it
would leave something on the machine the page no longer explains (Claude
Code's rule; Codex leaves them).

The project's own catalog — at the project root (the nearest `.git`, else
the cwd, never the home directory) — is listed too, under its label with
`(this project)`, while the project config layer is on
(`ALTER_ZERO_PROJECT_CONFIG`). It is not added anywhere and cannot be updated
or removed from the page; listing it costs nothing, and installing from it is
still an explicit choice that meets the review below.

## Installed plugins on disk

| Path | Holds |
| --- | --- |
| `{config_home}/plugins.json` | the added marketplaces and the installed plugins, each with `enabled` |
| `{config_home}/plugins/marketplaces/<name>/` | a git marketplace's clone |
| `{config_home}/plugins/cache/<marketplace>/<plugin>/` | an installed copy |
| `{config_home}/plugins/data/<plugin>-<marketplace>/` | the plugin's `PLUGIN_DATA` |

```json
{
  "marketplaces": {
    "acme-tools": {
      "source": { "kind": "git", "url": "https://github.com/acme/tools.git", "ref": "main" },
      "root": "/home/u/.alter-zero/plugins/marketplaces/acme-tools"
    }
  },
  "plugins": {
    "linter@acme-tools": {
      "enabled": true,
      "version": "1.2.0",
      "root": "/home/u/.alter-zero/plugins/cache/acme-tools/linter"
    }
  }
}
```

A plugin with no manifest also records its marketplace `entry` (the JSON
the catalog listed), since that entry is its manifest and the session loads
plugins from `plugins.json` alone, without reading any catalog.

It is one file per user, beside `mcp.json` and `trust.json`, because a plugin
is installed on a machine, not in a directory — the `/skills` page's
per-project switches still apply to each plugin skill. The file is written
read-modify-write over what is on disk, and **never over a file that does
not parse**: a typo in it turns plugins off for the session with a red toast
naming the file, rather than being replaced by a near-empty one.

The installed copy has **no version segment**, unlike Claude Code's and
Codex's caches: trust is keyed by a file's absolute path, so a versioned path
would re-ask about every unchanged hook after every update. An update swaps
the folder in place (staged beside it, renamed over it), and a hook that
really changed is asked about as changed.

**A local marketplace's relative plugin is loaded in place**, never copied —
Claude Code's rule, which is what makes a plugin under development pick up
its own edits on the next turn. Uninstalling one only forgets it: nothing
outside `{config_home}/plugins/` is ever deleted.

## Trust

A plugin can run code, so it meets the same review as every other source of
hooks and MCP servers (`docs/config-review.md`): **a plugin's hooks run only
once trusted, and its MCP servers start only once approved.** Skills,
commands and agent definitions are inert markdown, outside the review like
their standalone kind, and every command they lead the model to run still
meets the permission gate.

Installing or enabling a plugin with hooks or servers opens the review over
the page at once, showing every hook's command and every server's command or
URL verbatim, placeholders expanded — the inventory the detail page
summarised, now in full — so installing is the moment the user decides, not
a prompt at the next launch. Each plugin is its own section, `Plugin <name>`
over its file, and a servers page holding only plugins' servers says they
were found *in your plugins*. Trust is recorded the usual way, per hook and
per server fingerprint, so an update that changes either asks again, and one
that does not, does not. And a plugin's remote server may not be sent this
session's own credentials — its providers' API keys — through a `${VAR}`
reference, the project config's rule (`McpScope::Plugin`,
`mcp::resolve_config`): the review shows the reference, never the value.

The detail page of a plugin not yet installed carries Claude Code's warning
in this app's words: *Plugins can run code on your computer. Install only
plugins you trust.*

## The `/plugins` page

A composer-replacing page in the `/skills` family, opened mid-turn as freely
as its siblings (the streaming strip keeps its rows above it).

### The list

- **Header**: the `Plugins` title over a dim line that says what the tab
  holds and its counts — `Browse plugins from your marketplaces · 2
  installed · 43 listed` on `All`, `Installed on this machine · 2 installed ·
  1 enabled`, `github · acme/tools · 1 of 3 installed` on a marketplace's
  tab — replaced while an operation runs by its progress in the accent
  (`Installing linter…`), and after one by its result in green (`acme-tools
  added — pick a plugin and press Enter to install it`).
- **Tab strip**, one row: `All`, `Installed n`, one tab per marketplace (its
  `interface.displayName` else its name; a project catalog marked), and
  `+ Add`. The current tab is a chip on the accent with on-accent ink, the
  others dim; a strip wider than the terminal scrolls around the current tab
  behind dim `‹`/`›`. It stays on every compact rung of a short terminal,
  the last thing shed but the search line (Codex's tabs-stay-longest order).
- **Search line** `❯ {query}`, matching name, display name, the short
  description, marketplace, category and keywords, and scoped to the tab —
  switching tabs clears it.
- **Rows**: `→ {name}  {mark} {state}  {description}`, the name column
  aligned over every listed row, the description dim and `…`-cut:

  | State | Mark | When |
  | --- | --- | --- |
  | `enabled` | `✔` (green) | installed, on |
  | `disabled` | `◯` (dim) | installed, off |
  | `available` | `+` (dim) | listed, not installed |
  | `unsupported` | `·` (dim) | listed, but its source cannot be installed here |
  | `error` | `✗` (red) | installed, but it does not load (its folder gone, a manifest broken, its name another plugin's) |

  Installed rows come first, then by name. On `All` and `Installed` a
  plugin's marketplace leads its description (`acme-tools · Lints on save`).
- **Under the list**: the `(n/total)` counter, then the highlighted plugin's
  id, version and author on one dim row (`lint@acme-tools · v1.2.0 · Acme`),
  and its whole description — the page doubles as the catalog's reader.
- **Hint**: `←/→ tabs · enter details · space on/off · esc close`, with
  `ctrl+u update · ctrl+r remove · ` in front on an added git marketplace's
  tab (`ctrl+r remove · ` alone on a local one).

Keys: ←/→ and Tab/Shift+Tab move between tabs (wrapping, clearing the
search); ↑/↓ (wrapping), PageUp/PageDown, Home/End move the highlight; typing
searches and Backspace pops (a paste lands on the line too, its first line
only); **Space** turns an installed plugin on or off (it never types — the
`/skills` rule — and on a plugin that is not installed explains why it
cannot); **Enter** opens the detail page; Ctrl+U/Ctrl+R act on the current
marketplace tab; Esc clears the search, then closes; Ctrl+C closes.

### The `+ Add` tab

```
  Plugins
  Type owner/repo, a git URL or a local folder holding a catalog — or pick a suggestion

   All   Installed 0   + Add

  ❯

  → anthropics/claude-plugins-official  Claude Code's plugin directory
    openai/plugins                      Codex's curated plugins

  ←/→ tabs · type a source · enter add · esc close
```

The tab's search line **is** the source field: typing replaces the
suggestions with one row, the typed source over `Press Enter to add this
marketplace`, and Enter adds it — or, with nothing typed, the highlighted
suggestion. On success the new marketplace's tab opens with `{name} added —
pick a plugin and press Enter to install it` in its header and a toast; on
failure the tab stays, the line keeps its text, and the error is shown under
it in red **as git or the parser said it** (Codex throws the real message
away and shows a generic one; the real one is the only thing that says what
to fix). Typing again clears it.

### The detail page

```
  Plugins
  lint · available · acme-tools
  Lints every file the agent writes and stops a turn that leaves a failure behind.

  ❯ 1. Back to plugins   Return to the plugin list
    2. Install plugin    Install it and turn it on
       Version           1.2.0
       Author            Acme
       Format            Claude Code plugin
       Source            ./plugins/lint
       Skills            lint:fix
       Commands          lint:explain
       Agents            lint:reviewer
       Hooks             Stop (1)

  Plugins can run code on your computer. Install only plugins you trust.

  ↑/↓ choose · enter select · esc back
```

Numbered actions over aligned facts, the `/mcp` detail page's shape: `Back`,
then `Install plugin` — or, installed, `Enable`/`Disable` and `Uninstall`;
an `error` plugin offers `Uninstall` and its `Problem` row. A plugin not yet
installed shows the trust warning, and its components when they can be read
before installing (a relative source); a git source says `Listed once it is
installed`. A source this app cannot install greys its `Install plugin` row
out with the reason, and Enter on it toasts that reason. Digits jump to an
action and run it; Esc returns to the list with its tab, search and
highlight as they were.

When an operation changes the plugin under the page, the highlight stays
only on the same action — `Enable` and `Disable` being one switch — and
otherwise goes back to `Back`, so an Enter pressed again after `Install`
never lands on the `Disable` row that took its place.

### Removing a marketplace

```
  Plugins
  Remove the acme-tools marketplace?
  This also uninstalls its 2 plugins: linter, formatter.

  ❯ 1. Remove marketplace   Forget it and uninstall its plugins
    2. Back to plugins      Keep it

  ↑/↓ choose · enter select · esc back
```

### While something runs

Adding, updating and removing marketplaces and installing and uninstalling
plugins run on a worker thread (git can take seconds, and a network clone
far longer), one at a time: the header names it, the page stays navigable,
and a second operation started meanwhile is refused with a toast (`Installing
lint… — wait for it to finish`). Switching a plugin on or off is a write to
`plugins.json` and runs at once. A result reloads the catalog in place — the
tab, search and highlight kept — toasts what happened, and opens the trust
review when the change brought hooks or servers to decide on. Every git call
is non-interactive (`GIT_TERMINAL_PROMPT=0`, ssh in batch mode, run detached
from the terminal), honours the cancel token a quit trips, and is bounded in
time (`GIT_TIMEOUT`), so a private repository fails with git's own message
instead of a prompt fighting the TUI for the keyboard. A worker that panics
still answers, so the page never stays busy.

### A terminal too short for the page

The family's ladder (`docs/view-flow.md` *A page that sheds rows before it
flows*): the description cut to one row, then gone with the counter and the
meta row, then the header — leaving the tab strip, the search line, three
rows between the reserved `↑`/`↓` slots, and the hint — and below that the
rungs every search-line picker sheds to, the tab strip kept with the search
line. The list page never flows; the detail and remove pages are framed
pages that flow like any other when taller than the terminal.

## When a change takes effect

| Change | Skills, commands, agents | Hooks | MCP servers |
| --- | --- | --- | --- |
| install / enable | at once in `/skills`; the model's listing from the next turn | at once, once trusted | at once, once approved |
| uninstall / disable | the same | at once | stopped at once |

No restart. A change folds into every registry a plugin contributes to
(`tui::plugins`' `apply_plugin_change`): the skills and agents walks re-run,
the hooks rebind live (`ModelSession::set_hooks_file`), and the MCP manager
adds, holds and drops a plugin's servers in place
(`McpManager::replace_plugin_servers`). The plugin set is also re-read at
every turn start beside the skills walk, so a plugin edited on disk (one
being developed in a local marketplace) is picked up the way a `SKILL.md`
is; its hooks and servers change only through the page, where the review
can ask about them.

A plugin that will not load — its folder gone, a broken manifest, a name
another plugin has — costs only itself: one red toast at startup or at the
turn that finds it (`Plugin: lint@acme: … (+N more)`), said once per
problem, and an `error` row on the page.

## Settings and switches

- `ALTER_ZERO_PLUGINS=0` turns the plugin system off: no plugin is loaded,
  and the page opens under a note saying why. It still installs, removes and
  switches; what it installs loads in a session with plugins on.
- `ALTER_ZERO_PLUGINS_FILE` relocates `plugins.json`; the folders follow it
  (`{dir of the file}/plugins/`), which is how a test keeps a run hermetic.
  With neither it nor a config home there is nowhere to install: the page
  opens under the off note and an operation toasts why.

## What is deliberately not here

- **npm, archive and command sources**: listed, never installed (an install
  script or a shell command at install time is a different trust question).
- **`userConfig`**, LSP servers, output styles, themes, monitors, `bin/`.
- **`$ARGUMENTS` and inline `` !`cmd` ``** in plugin commands: the body
  reaches the model as written, the way every skill does (`docs/skills.md`
  *Why there are no arguments*); the model reads the user's message for the
  arguments and runs a command itself, through the permission gate.
- **Install scopes** (Claude Code's project/local): one install per user.
- **Auto-update**: a marketplace moves only on Ctrl+U.
- Codex's ChatGPT-only pieces: apps, remote catalogs, admin policy.

## Module layout

- `src/plugins/` (pure, unit-tested from fixtures): `id` (names, ids,
  reserved names), `manifest` (format detection and the three parsers),
  `components` (a plugin root's skills, commands, agents, hooks and servers),
  `marketplace` (catalogs and entry sources), `source` (the `+ Add` line's
  grammar), `state` (`plugins.json`), `set` (the session's enabled plugins,
  loaded, one per name), `catalog` (the page's snapshot), `expand`
  (placeholders).
- `src/plugins/store.rs`: the filesystem and git half — clone, copy, swap,
  remove — tested against temp folders and local git repositories.
- `src/app/plugins_menu.rs` (the page's state and keys) and
  `src/ui/plugins_view.rs` (its one line builder), the picker family's split.
- `src/tui/plugins.rs`: open, apply, the worker and its results, and the
  fold of a change into the skills, agents, hooks and MCP registries.
- `scripts/smoke/phases/161-plugins.sh` drives it end to end against a real
  local marketplace: add, detail, install, the review, the switch, and a
  second process that lists the plugin's skills.
