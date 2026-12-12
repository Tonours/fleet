import { View, div, image, svg } from "gpui-kit";
import { v_flex, h_flex, Input, InputState } from "gpui-base";
import { appHome, closeOverlay, exec, keys, layout, nextCommand, notify, openOverlay, props, readTextFile, run, shared, setShared, spaces, terminals, theme } from "herdr";
// Newer app functions, read only when the running app has them.
import * as herdr from "herdr";

const BOARD_VERSION = 1;
const POLL_MS = 5000;
const READ_MS = 2500;
const RESERVATION_MS = 3000;
const STALE_MS = 30000;
const WAKE_MS = 90000;
const REOPEN = "The owner reopened this thread from the Fleet window: give your status in one line, then wait.";
const FOLDED = /^(space-group:others$|work:)/;
const plural = (count, one, many = `${one}s`) => `${count} ${count > 1 ? many : one}`;
const TEXT = {
  questions: (count) => plural(count, "question"),
  prs: (count) => `${count} PR`,
  reviews: (count) => plural(count, "review"),
  others: (count) => plural(count, "autre"),
  calm: (count) => plural(count, "thread actif", "threads actifs"),
  unread: "fleet illisible",
  format: "fleet et le mod ne lisent pas le même format de board : mets l'un des deux à jour",
  formatBar: "fleet ≠ mod : format",
  stale: "fleet pas à jour",
  tabs: { yours: "À toi", prs: "PR", work: "Chantiers" },
  empty: "Rien ne t'attend.",
  alone: (count) => (count > 1 ? `${count} threads avancent seuls.` : `${count} thread avance seul.`),
  groups: { questions: "Questions", prs: "Tes PRs", reviews: "Reviews demandées", others: "Autres" },
  prGroups: { review: "À reviewer", blocked: "CI rouge · conflit", feedback: "Retours", merge: "Prêt à merger", waiting: "En attente" },
  proposal: (agent) => `Proposition · ${agent}`,
  recommended: (words) => `Recommandé : ${words}`,
  placeholder: "Réponse courte…",
  send: "Envoyer",
  approve: "Approuver",
  reject: "Rejeter",
  reasons: { wrong: "Faux", unneeded: "Inutile", style: "Style", other: "Autre" },
  hidden: (count) => `${plural(count, "autre")} dans fleet topo`,
  merge: "à merger",
  red: "CI rouge",
  noThread: "Aucun thread actif.",
  noPr: "Aucune PR ouverte.",
  search: "Filtrer…",
  palette: "Search or run",
  waiting: (count) => `${count} à toi`,
  noMatch: "Aucun résultat.",
  close: "Fermer",
  sleep: "Mettre en sleep",
  resolve: "Clore",
  outcomes: { done: "Terminé", abandoned: "Abandonné" },
  asleep: "en sleep",
  waking: "réveil…",
  noPane: "Pas de terminal après 90 s : voir fleet topo.",
};

const icon = (name) => `mods/fleet/${name}.svg`;
const boardKey = (config) => `fleet-feed:${JSON.stringify([config.bin, Object.entries(config.env ?? {}).sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0)])}`;
const liveTerminal = (id) => terminals().find((item) => item.state === "live" && !String(item.address ?? "").includes("/") && item.labels?.["fleet.thread"] === id);
const prUrl = (row) => `https://github.com/${row.repo}/pull/${row.number}`;
/** An empty query, or one found in the text a row shows, any case. */
const matches = (query, ...texts) => !query || texts.filter(Boolean).join(" · ").toLowerCase().includes(query);
const prMatches = (query, row) => matches(query, `#${row.number}`, row.repo, row.title);

/** PR rows the board flags for the owner. */
function flaggedPrs(data) {
  return (data?.prs?.groups ?? []).flatMap((group) => group.items ?? []).filter((row) => row.forYou === true);
}

/** What waits on the owner, one entry per decision. */
function needsOf(data) {
  return (data.stages ?? []).filter((stage) => stage.stage === "needs").flatMap((stage) => stage.topics.flatMap((topic) => decisionsOf(topic).map((item) => ({ topic, item }))));
}

const membersOf = (data) => (data.stages ?? []).flatMap((stage) => stage.topics.flatMap((topic) => topic.members ?? []));
const over = (member) => member.stage === "failed" || member.stage === "done";

const activeThreads = (data) => membersOf(data).filter((member) => !over(member)).length + (data.moreLive ?? 0);

/** Shell lines that decide a need the window cannot. */
function commandsOf({ topic, item }) {
  if (item.kind === "question" && item.grouped) return ["Ouvre cette décision dans Fleet Desktop pour répondre à toutes les questions."];
  if (item.kind === "question") return [`fleet context --question ${shellWord(item.id)}`];
  if (item.kind === "proposal") return [`fleet context --proposal ${shellWord(item.id)}`];
  if (item.kind === "unknown") return [`fleet context --proposal ${shellWord(item.id)}`, `fleet settle ${shellWord(item.id)} done|failed`];
  if (item.kind === "trust") return [`cd ${shellWord(item.id)} && claude`];
  if (item.kind === "blocked") return [`fleet jump ${shellWord(item.id)}`];
  return [`fleet topo ${shellWord(topic.name)}`];
}

/** What waits on the owner, counted by category. */
function countsOf(data) {
  const needs = needsOf(data);
  const asked = needs.filter(({ item }) => item.kind === "question" || item.kind === "proposal").length;
  return [
    ["questions", asked],
    ["prs", data.prs?.forYou ?? 0],
    ["reviews", data.prs?.requests?.length ?? 0],
    ["others", needs.length - asked + (data.hidden ?? 0)],
  ].filter(([, count]) => count > 0);
}

/** The bar's words: what waits on the owner by category, else how many threads run. */
function barText(data) {
  const counts = countsOf(data);
  if (counts.length) return { hot: true, text: counts.map(([key, count]) => TEXT[key](count)).join(" · ") };
  return { hot: false, text: TEXT.calm(activeThreads(data)) };
}

/** A path as one shell word, by the rule `fleet topo` uses (`render.rs` `shell_word`). */
function shellWord(path) {
  if (/^[A-Za-z0-9_./-]+$/.test(path)) return path;
  if (!/[\p{Cc}\p{Cf}]/u.test(path)) return `'${path.replaceAll("'", "'\\''")}'`;
  const octal = (char) => encodeURIComponent(char).split("%").slice(1).map((hex) => `\\${parseInt(hex, 16).toString(8).padStart(3, "0")}`).join("");
  return `$'${path.replaceAll("\\", "\\\\").replaceAll("'", "\\'").replace(/[\p{Cc}\p{Cf}]/gu, octal)}'`;
}

async function readConfig() {
  try {
    const config = JSON.parse((await readTextFile(`${appHome()}/mods/fleet/.fleet.json`)) ?? "{}");
    return config.bin ? config : null;
  } catch {
    return null;
  }
}

function stored(key, fallback) {
  try {
    return JSON.parse(localStorage.getItem(key) ?? "null") ?? fallback;
  } catch {
    return fallback;
  }
}

function store(key, value) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {}
}

const THREAD_SPACE = /^fleet:[^/]+\/[^/]+$/;
const fleetName = (label) => (label?.startsWith("fleet:") ? label.slice("fleet:".length) : label) || null;

/** Give unnamed spaces and tabs Fleet's titles. A thread space still named
 *  with the former `↳` marker gets its plain title back. */
function fleetRenames(spaceList, terminalList) {
  const labelsWhere = (key, id) => terminalList.map((terminal) => terminal.labels ?? {}).filter((labels) => labels[key] === id);
  const renames = [];
  for (const space of spaceList) {
    if (space.machine !== null) continue;
    const spaceLabel = labelsWhere("herdr.space", space.id).map((labels) => labels["fleet.space"]).find(Boolean);
    const spaceName = fleetName(spaceLabel);
    if (!spaceName) continue;
    const marked = THREAD_SPACE.test(spaceLabel) && space.name === `↳ ${spaceName}`;
    if (space.name !== spaceName && (!space.named || marked)) {
      renames.push(["space.rename", { id: space.id, name: spaceName }]);
    }
    for (const tab of space.tabs) {
      const tabName = fleetName(labelsWhere("herdr.tab", tab.id).map((labels) => labels["fleet.label"]).find(Boolean));
      if (!tab.named && tabName && tabName !== spaceName && tab.name !== tabName) renames.push(["tab.rename", { id: tab.id, name: tabName }]);
    }
  }
  return renames;
}

/** Herdr's rail rule (its `sheet-side` mod): a sidebar narrower than this draws compact cells. */
const RAIL_PX = 160;
const RAIL_CELL = 32;
/** A name never shrinks below this next to its tail, as in Herdr's list. */
const NAME_MIN = 48;

/** Herdr's letter marks: one strong color per hue, light and dark alike (its `sheet-side` mod). */
const STRONG = { ansi6: "#1b8a7e", ansi3: "#c8653a", ansi4: "#3f74d9", ansi5: "#7461e0", ansi2: "#2f8f55", ansi1: "#c24f84" };
const DEFAULT_COLOR = "ansi6";
const NEW_SPACE_ICON = "mods/workspace-chrome/plus.svg";

/** The layout's Space marks choice (Settings > Look): `letter` or a color dot. */
const lettersOn = () => herdr.layoutOptions?.()?.space_marks === "letter";

/** The fill a space's mark shows, as Herdr picks it from `space.colors`. */
function markFill(t, color) {
  const token = typeof color === "string" ? color : DEFAULT_COLOR;
  if (lettersOn() && STRONG[token]) return STRONG[token];
  return /^#[0-9a-f]{6}$/i.test(token) ? token : t[token] ?? t[DEFAULT_COLOR] ?? t.accent;
}

/** White on Herdr's strong colors; on a custom one, dark initials on a light or mid fill (WCAG relative luminance, 0.18 split). */
function inkOn(fill) {
  const hex = /^#([0-9a-f]{6})$/i.exec(fill)?.[1];
  if (!hex || Object.values(STRONG).includes(fill)) return "#ffffff";
  const [r, g, b] = [0, 2, 4].map((at) => parseInt(hex.slice(at, at + 2), 16) / 255).map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.18 ? "#1b1b1b" : "#ffffff";
}

function layoutNode(node, id) {
  if (node?.id === id) return node;
  for (const child of node?.children ?? []) {
    const found = layoutNode(child, id);
    if (found) return found;
  }
  return null;
}

/** Spaces the Fleet way: agents without a project under Fleet, then each
 *  project in first-seen order with its threads, then other spaces: project
 *  agents and the spaces Fleet did not label (other apps, other machines).
 *  Labels join only local spaces and local terminals; the oldest labelled live
 *  terminal (else the oldest ended one) names the space, and only live
 *  terminals need you. `members` maps a thread id to its board member; a
 *  thread needs you too when its own PR is in `flagged`, and one that failed
 *  or resolved is left out unless it needs you. */
function fleetSpaces(spaceList, terminalList, members, flagged = new Set()) {
  const local = terminalList.filter((terminal) => !String(terminal.address ?? "").includes("/"));
  const fleet = { key: "fleet", title: "Fleet", rows: [] };
  const projects = new Map();
  const others = { key: "others", title: "Other spaces", rows: [] };
  for (const space of spaceList) {
    const mine = space.machine === null ? local.filter((terminal) => terminal.labels?.["herdr.space"] === space.id) : [];
    const live = mine.filter((terminal) => terminal.state === "live");
    const oldest = (list) => list.filter((terminal) => terminal.labels["fleet.space"]).sort((a, b) => (a.created_ms ?? 0) - (b.created_ms ?? 0))[0]?.labels;
    const labels = oldest(live) ?? oldest(mine);
    const needs = space.status === "blocked" || live.some((terminal) => terminal.labels["fleet.state"] === "needs you");
    const row = { space, kind: "other", title: space.name, needs, member: null };
    if (!labels) {
      others.rows.push(row);
      continue;
    }
    const label = labels["fleet.space"];
    const thread = THREAD_SPACE.test(label);
    const declared = labels["fleet.project"];
    const project = thread ? label.slice("fleet:".length).split("/")[0] : declared && declared !== "-" ? declared : null;
    row.kind = thread ? "thread" : "agent";
    if (thread && space.name === fleetName(label)) row.title = space.name.slice(project.length + 1);
    row.member = members.get(labels["fleet.thread"]) ?? null;
    if (row.member?.pr && flagged.has(row.member.pr.url)) row.needs = true;
    if (!row.needs && row.member && over(row.member)) continue;
    if (!project) {
      fleet.rows.push(row);
      continue;
    }
    if (!thread) {
      others.rows.push(row);
      continue;
    }
    if (!projects.has(project)) projects.set(project, { key: `project:${project}`, title: project, rows: [] });
    projects.get(project).rows.push(row);
  }
  return [fleet, ...projects.values(), others].filter((group) => group.rows.length);
}

/** The title and subject a need's card shows. */
function needText({ topic, item }) {
  if (item.kind === "question") {
    const thread = topic.members?.[0];
    return [thread ? `${thread.project} · ${thread.slug}` : topic.name, item.text ?? item.label];
  }
  if (item.kind === "proposal") {
    const proposal = topic.proposal;
    return [TEXT.proposal([proposal?.agent, proposal?.project].filter(Boolean).join(" · ") || topic.name), proposal?.summary ?? topic.excerpt ?? item.label];
  }
  return [topic.name, [...new Set([item.label, topic.excerpt])].filter(Boolean).join(" · ")];
}

function decisionsOf(topic) {
  if (topic.decisions.length) return topic.decisions;
  return [{ kind: topic.kind, id: topic.id, label: topic.excerpt ?? topic.fact }];
}

export default class Fleet extends View {
  init(_props, cx) {
    this.handle = cx.focus_handle();
    this.config = null;
    this.loaded = false;
    this.raw = "";
    this.data = null;
    this.lastGood = 0;
    this.shownStale = false;
    this.folds = stored("folds", {});
    this.renamed = new Set();
    this.overlay = props()?.overlay ?? null;
    this.tab = "yours";
    this.replies = new Map();
    this.problems = new Map();
    this.rejecting = null;
    this.closing = null;
    this.hovered = null;
    this.waking = new Set();
    this.acting = null;
    if (this.overlay) {
      this.search = InputState.new({ placeholder: TEXT.search });
      this.search.on("change", (_event, cx) => cx.notify());
      this.takeKeyboard();
      cx.timer.after(600, () => this.takeKeyboard());
    }
    this.refresh(cx);
    cx.spawn(async () => {
      for (;;) {
        if ((await nextCommand()) === "focus") this.takeKeyboard();
      }
    });
  }

  /** The window gives the keyboard to its search field, so typing filters. */
  takeKeyboard() {
    if (!this.closed) (this.search ?? this.handle).focus();
  }

  program(name, args) {
    const settings = Object.entries(this.config.env ?? {}).map(([key, value]) => `${key}=${value}`);
    return ["/usr/bin/env", ...settings, `${this.config.bin}/${name}`, ...args];
  }

  exec(name, args, options) {
    const [command, ...rest] = this.program(name, args);
    return exec(command, rest, options);
  }

  async readBoard(cx) {
    const key = boardKey(this.config);
    while (!this.closed) {
      const previous = shared(key);
      const now = Date.now();
      const age = now - previous?.startedAt;
      if (age >= 0 && age < POLL_MS && typeof previous?.raw === "string") return previous;
      if (age >= 0 && age < RESERVATION_MS && previous?.token && previous.raw === undefined) {
        await cx.sleep(50);
        continue;
      }
      // Herdr shares serialized values, not promises. An expired or invalidated
      // reservation may be replaced; only its current owner can publish a reply.
      const token = `${now}:${Math.random()}`;
      setShared(key, { token, startedAt: now });
      this.fetching = { key, token };
      let raw;
      try {
        const result = await this.exec("fleet", ["topo", "--json"], { timeout: READ_MS });
        if (result.code !== 0) throw Error(result.stderr.trim() || `fleet exited ${result.code}`);
        raw = result.stdout.trim();
        JSON.parse(raw);
      } catch (error) {
        raw = JSON.stringify({ ok: false, error: "error", detail: String(error?.message ?? error) });
      }
      this.fetching = null;
      if (this.closed) return null;
      if (shared(key)?.token !== token) continue;
      const result = { token, startedAt: now, at: Date.now(), raw };
      setShared(key, result);
      return result;
    }
    return null;
  }

  refresh(cx) {
    if (this.closed) return;
    if (this.loading) {
      this.again = true;
      return;
    }
    this.loading = true;
    this.again = false;
    this.pollTimer?.cancel();
    cx.spawn(async (cx) => {
      let changed = false;
      let good = false;
      let nextPoll;
      try {
        const config = await readConfig();
        changed = JSON.stringify(config) !== JSON.stringify(this.config);
        if (this.config && (!config || boardKey(config) !== boardKey(this.config))) {
          this.data = null;
          this.raw = "";
          this.lastGood = 0;
        }
        this.config = config;
        if (!config) return;
        const result = await this.readBoard(cx);
        if (!result) return;
        nextPoll = result.startedAt + POLL_MS;
        let { raw } = result;
        let data = JSON.parse(raw);
        if (data.ok === true && data.version !== BOARD_VERSION) {
          data = { ok: false, error: "format", detail: `board version ${data.version ?? "absent"}, the mod reads ${BOARD_VERSION}` };
          raw = JSON.stringify(data);
        }
        good = data.ok === true;
        if (!good) {
          changed = this.failed(raw, data) || changed;
        } else if (raw !== this.raw) {
          this.raw = raw;
          this.data = data;
          changed = true;
        }
        if (good) {
          this.lastGood = result.at;
          this.syncReplies();
        }
      } catch (error) {
        const raw = JSON.stringify({ ok: false, error: "error", detail: String(error?.message ?? error) });
        changed = this.failed(raw, JSON.parse(raw)) || changed;
      } finally {
        if (this.closed) return;
        this.name();
        changed = changed || !this.loaded;
        this.loaded = true;
        if (good) this.alertUncovered(this.data);
        this.loading = false;
        const stale = this.stale();
        if (changed || stale !== this.shownStale) {
          this.shownStale = stale;
          cx.notify();
        }
        if (this.again) this.refresh(cx);
        else {
          const delay = nextPoll === undefined ? POLL_MS : Math.max(0, Math.min(POLL_MS, nextPoll - Date.now()));
          this.pollTimer = cx.timer.after(delay, (cx) => this.refresh(cx));
        }
      }
    });
  }

  name() {
    for (const [command, args] of fleetRenames(spaces(), terminals())) {
      const key = JSON.stringify([command, args]);
      if (this.renamed.has(key)) continue;
      this.renamed.add(key);
      try {
        run(command, args);
      } catch {}
    }
  }

  /** Keep the last successful fetch; a failure shows only before one, a format mismatch always. */
  failed(raw, data) {
    const held = this.data?.ok || this.data?.error === "format";
    if ((held && data.error !== "format") || raw === this.raw) return false;
    this.raw = raw;
    this.data = data;
    return true;
  }

  stale() {
    return Boolean(this.data?.ok) && Date.now() - this.lastGood > STALE_MS;
  }

  alertUncovered(data) {
    // The daemon covers questions and events; effects and trust still need an alert.
    const needs = new Map(needsOf(data)
      .filter(({ item }) => ["proposal", "unknown", "trust"].includes(item.kind))
      .map(({ topic, item }) => [`${item.kind}:${item.id}`, { ...item, project: topic.name }]));
    const ids = [...needs.keys()];
    const key = `fleet-needs-notified:${this.config.env?.FLEET_DATA_DIR ?? this.config.bin}`;
    const previous = shared(key);
    const at = Date.parse(data.at ?? "") || 0;
    const now = Date.now();
    if (previous && at < previous.at && previous.at <= now + 60_000) return;
    const seen = { ...(previous?.seen ?? {}) };
    const fresh = ids.filter((id) => !(id in seen) && (!data.desktopQuiet || needs.get(id).kind === "unknown"));
    for (const id of ids) seen[id] = now;
    // Retain inactive identities for a day so a late copy cannot replay them.
    const active = new Set(ids);
    for (const [id, when] of Object.entries(seen)) {
      if (!active.has(id) && when < now - 86_400_000) delete seen[id];
    }
    const inactive = Object.keys(seen).filter((id) => !active.has(id)).sort((a, b) => seen[a] - seen[b]);
    for (const id of inactive.slice(0, Math.max(0, Object.keys(seen).length - 1000))) delete seen[id];
    const hidden = data.hidden ?? 0;
    setShared(key, { at, seen, hidden });
    const added = data.desktopQuiet ? 0 : Math.max(0, hidden - (previous?.hidden ?? 0));
    if (previous && (fresh.length > 0 || added > 0)) {
      const count = fresh.length + added;
      const trust = fresh.map((id) => needs.get(id)).filter((item) => item.kind === "trust").map((item) => `trust ${item.project}: cd ${shellWord(item.id)} && claude, accept once`);
      const body = [`${count} new ${count === 1 ? "action needs" : "actions need"} you. See fleet topo; act with fleet approve, reject or settle.`, ...trust].join("\n");
      notify({ title: "fleet", body, level: "warning" });
    }
  }

  fold(key) {
    return this.folds[key] ?? FOLDED.test(key);
  }

  toggle(key, cx) {
    this.folds = { ...this.folds, [key]: !this.fold(key) };
    store("folds", this.folds);
    cx.notify();
  }

  press(el, t, label, onClick) {
    return el
      .role("button")
      .accessibility_label(label)
      .tab_index(0)
      .focus((s) => s.border_1().border_color(t.accent))
      .on_key_down((event, cx) => {
        if (event.is_held || (event.key !== "enter" && event.key !== "space")) return;
        cx.stop_propagation();
        onClick(cx);
      });
  }

  iconButton(t, id, name, tooltip, onClick) {
    return this.press(div().id(id), t, tooltip, onClick)
      .size(26)
      .flex()
      .flex_none()
      .items_center()
      .justify_center()
      .rounded(7)
      .text_color(t.dim)
      .cursor_pointer()
      .hover((s) => s.bg(t.hover).text_color(t.foreground))
      .on_click((_event, cx) => onClick(cx))
      .accessibility_label(tooltip)
      .tooltip(tooltip)
      .child(svg(name).size(15));
  }


  /** A foldable group head, drawn like Herdr's machine groups: title, count, then the chevron. */
  heading(t, key, title, count, color) {
    const folded = this.fold(key);
    return this.press(h_flex().id(`heading-${key}`), t, `${title}, ${folded ? "folded" : "open"}`, (cx) => this.toggle(key, cx))
      .h(26)
      .flex_none()
      .px(8)
      .gap(7)
      .items_center()
      .rounded(6)
      .text_size(11)
      .text_color(color)
      .cursor_pointer()
      .hover((s) => s.bg(t.hover))
      .on_click((_event, cx) => this.toggle(key, cx))
      .child(div().flex_1().min_w(0).truncate().child(title))
      .when(count !== null, (el) => el.child(div().flex_none().child(String(count))))
      .child(svg(icon(folded ? "chevron-right" : "chevron-down")).size(11).flex_none().text_color(t.dim));
  }

  close() {
    this.closed = true;
    for (const reply of this.replies.values()) reply.input.release();
    this.search?.release();
    this.pollTimer?.cancel();
    if (this.fetching && shared(this.fetching.key)?.token === this.fetching.token) setShared(this.fetching.key, null);
  }

  /** Board members by thread id while the board is fresh: a stale board shows no PRs. */
  boardMembers() {
    if (!this.data?.ok || this.stale()) return new Map();
    return new Map(membersOf(this.data).map((member) => [member.id, member]));
  }

  selectSpace(space) {
    run("space.select", { id: space.id });
  }

  spaceMenu(space) {
    openOverlay({ mod: "menu", kind: "popup", width: 200, height: 260, props: { tab: "space", target: { id: space.id } } });
  }

  spaceStatus(t, row) {
    return div().id(`space-status-${row.space.id}`).w(12).flex_none().flex().justify_center()
      .when(row.needs, (el) => el.tooltip("needs you").text_color(t.blocked).child("●"));
  }

  /** A thread's branch, else the space's mark as Herdr draws it: a color dot, a size up on
   *  the rail, or a colored square with the first letter. */
  spaceMark(t, row, rail) {
    const { space } = row;
    if (row.kind === "thread") {
      return h_flex().id(`space-branch-${space.id}`).w(15).flex_none().justify_center().text_color(t.dim).child(svg(icon("git-branch")).size(13));
    }
    const fill = markFill(t, shared("space.colors")?.[space.id]);
    if (lettersOn()) {
      return h_flex().size(18).flex_none().rounded(5).bg(fill).items_center().justify_center().text_size(10.5).font_bold().text_color(inkOn(fill)).child([...space.name][0]?.toUpperCase() ?? "?");
    }
    if (rail) return div().size(12).flex_none().rounded(4).bg(fill).opacity(space.active ? 1 : 0.75);
    return h_flex().w(15).flex_none().items_center().justify_center().child(div().size(9).rounded(3).bg(fill));
  }

  spaceRow(t, row) {
    const { space } = row;
    const thread = row.kind === "thread";
    const pr = row.member?.pr;
    return this.press(h_flex().id(`space-${space.id}`), t, `Select ${space.name}`, () => this.selectSpace(space))
      .h(thread ? 28 : 30)
      .flex_none()
      .px(8)
      .gap(9)
      .items_center()
      .rounded(7)
      .cursor_pointer()
      .when(space.active, (el) => el.bg(t.selected))
      .when(!space.active, (el) => el.hover((s) => s.bg(t.hover)))
      .on_click(() => this.selectSpace(space))
      .on_mouse_down("right", () => this.spaceMenu(space))
      .child(this.spaceMark(t, row, false))
      .child(div().id(`space-name-${space.id}`).flex_initial().min_w(NAME_MIN).truncate().text_color(space.active ? t.foreground : t.muted)
        .tooltip([space.name, pr && `#${pr.number} ${pr.state?.toLowerCase() ?? ""}`.trim()].filter(Boolean).join(" · ")).child(row.title))
      // The tail Herdr gives a space its git facts: here the thread's PR.
      .child(h_flex().flex_auto().min_w(0).justify_end().items_center().text_size(11.5).text_color(t.dim)
        .when(Boolean(pr), (el) => el.child(div().id(`space-pr-${space.id}`).flex_none().child(`#${pr?.number}`))))
      .child(this.spaceStatus(t, row));
  }

  spaceCell(t, row) {
    const { space } = row;
    return h_flex().flex_none().justify_center().child(this.press(h_flex().id(`space-${space.id}`), t, `Select ${space.name}`, () => this.selectSpace(space))
      .relative()
      .w(RAIL_CELL)
      .h(26)
      .rounded(6)
      .justify_center()
      .items_center()
      .when(space.active, (el) => el.bg(t.selected))
      .when(!space.active, (el) => el.hover((s) => s.bg(t.hover)))
      .tooltip(space.name)
      .on_click(() => this.selectSpace(space))
      .on_mouse_down("right", () => this.spaceMenu(space))
      .child(this.spaceMark(t, row, true))
      .child(div().absolute().right(0).text_size(10).child(this.spaceStatus(t, row))));
  }

  /** Herdr's search field: on macOS the sidebar list carries it, under the window buttons. */
  paletteField(t) {
    return this.press(h_flex().id("space-search"), t, TEXT.palette, () => run("app.palette"))
      .h(28)
      .flex_1()
      .min_w(0)
      .items_center()
      .px(9)
      .gap(8)
      .rounded(7)
      .bg(t.hover)
      .text_color(t.dim)
      .hover((s) => s.bg(t.selected).text_color(t.foreground))
      .cursor_pointer()
      .on_click(() => run("app.palette"))
      .child(image("frame/welcome/herdr.png").size(16).rounded(4).flex_none())
      .child(div().flex_1().min_w(0).truncate().text_size(12.5).child(TEXT.palette));
  }

  /** What waits on the owner, in the Spaces heading: the window has no status row. */
  waiting(t) {
    if (!this.data?.ok) return null;
    const count = countsOf(this.data).reduce((sum, [, value]) => sum + value, 0);
    if (!count) return null;
    const label = TEXT.waiting(count);
    return this.press(div().id("spaces-waiting"), t, label, () => run("mod.open", { name: "fleet" }))
      .text_color(t.blocked)
      .cursor_pointer()
      .tooltip(barText(this.data).text)
      .on_click(() => run("mod.open", { name: "fleet" }))
      .child(label);
  }

  spacesSidebar(t) {
    const groups = fleetSpaces(spaces(), terminals(), this.boardMembers(), new Set(flaggedPrs(this.data).map(prUrl)));
    const rail = (layoutNode(layout(), "sidebar")?.size?.px ?? Infinity) < RAIL_PX;
    const shown = herdr.window?.();
    const search = !rail && shown?.platform === "macos" && !shown.fullscreen;
    const body = rail
      ? groups.flatMap((group) => group.rows.map((row) => this.spaceCell(t, row)))
      : groups.flatMap((group) => {
        const key = `space-group:${group.key}`;
        const needs = group.rows.filter((row) => row.needs).length;
        return [this.heading(t, key, group.title, needs || null, needs ? t.blocked : t.dim), ...(this.fold(key) ? [] : group.rows.map((row) => this.spaceRow(t, row)))];
      });
    const waiting = rail ? null : this.waiting(t);
    return v_flex()
      .id("root")
      .track_focus(this.handle)
      .size_full()
      .min_h(0)
      .bg(t.chrome)
      .text_size(13)
      .text_color(t.foreground)
      .when(search, (el) => el.child(h_flex().flex_none().px(8).child(this.paletteField(t))))
      .child(h_flex().h(30).flex_none().mt(1).items_center().text_size(11.5).font_medium().text_color(t.dim)
        .when(rail, (el) => el.justify_center())
        .when(!rail, (el) => el.mx(8).px(8).justify_between().child(h_flex().min_w(0).gap(6).items_center().child("Spaces").when(Boolean(waiting), (row) => row.child(waiting))))
        .child(this.iconButton(t, "space-new", NEW_SPACE_ICON, "New space", () => run("space.new"))))
      .child(v_flex().id("space-list").flex_1().min_h(0).px(rail ? 0 : 8).overflow_y_scrollbar().children(body));
  }

  bar(t) {
    const unread = this.loaded && !this.data?.ok;
    const { hot, text } = unread ? { hot: false, text: this.data?.error === "format" ? TEXT.formatBar : TEXT.unread } : this.data ? barText(this.data) : { hot: false, text: "fleet" };
    return this.press(h_flex().id("bar"), t, text, () => run("mod.open", { name: "fleet" }))
      .track_focus(this.handle)
      .size_full()
      .px(14)
      .gap(8)
      .items_center()
      .bg(t.chrome)
      .text_size(11.8)
      .text_color(unread ? t.blocked : hot ? t.foreground : t.muted)
      .when(hot, (el) => el.child(div().size(6).rounded(3).bg(t.blocked)))
      .child(text)
      .cursor_pointer()
      .on_click(() => run("mod.open", { name: "fleet" }))
      .when(this.stale(), (el) => el.child(div().id("bar-stale").text_color(t.blocked).child(`· ${TEXT.stale}`)));
  }

  /** Questions the window can answer: faithful text with its freshness token. */
  answerable() {
    return new Map(needsOf(this.data).filter(({ item }) => item.kind === "question" && !item.grouped && item.seen).map(({ item }) => [item.id, item]));
  }

  /** One input per answerable question, made outside render and kept across reads. */
  syncReplies() {
    if (!this.overlay) return;
    const questions = this.answerable();
    for (const [id, reply] of this.replies) {
      if (questions.has(id)) continue;
      reply.input.release();
      this.replies.delete(id);
    }
    for (const id of questions.keys()) {
      if (this.replies.has(id)) continue;
      const reply = { input: InputState.new({ placeholder: TEXT.placeholder }), seen: null };
      // The token of the question as it read when the reply began, or when it
      // was first edited after a refusal.
      reply.input.on("change", () => {
        const kept = this.problems.has(id) ? null : reply.seen;
        this.problems.delete(id);
        reply.seen = reply.input.value() ? kept ?? this.answerable().get(id)?.seen ?? null : null;
      });
      reply.input.on("submit", (_event, cx) => this.sendReply(id, cx));
      this.replies.set(id, reply);
    }
  }

  sendReply(id, cx) {
    const reply = this.replies.get(id);
    const text = reply?.input.value().trim();
    const seen = reply?.seen;
    if (text && seen) this.act(id, ["answer-question", id, `--text=${text}`, `--seen=${seen}`], cx);
  }

  /** Run one fleet verb on a need, then read the board again. */
  act(id, args, cx) {
    if (this.acting) return;
    this.acting = id;
    this.problems.delete(id);
    cx.notify();
    cx.spawn(async (cx) => {
      let problem = null;
      try {
        const result = await this.exec("fleet", args);
        if (result.code !== 0) problem = result.stderr.trim() || `fleet exited ${result.code}`;
      } catch (error) {
        problem = String(error?.message ?? error);
      }
      this.acting = null;
      if (this.closed) return;
      if (problem) this.problems.set(id, problem);
      this.rejecting = null;
      this.closing = null;
      setShared(boardKey(this.config), null);
      this.refresh(cx);
      cx.notify();
    });
  }

  /** A control of the window: a press on it does not drag the window. */
  control(el, t, label, onClick) {
    return this.press(el, t, label, onClick)
      .cursor_pointer()
      .on_mouse_down("left", (_event, cx) => {
        this.takeKeyboard();
        cx.stop_propagation();
      })
      .on_click((_event, cx) => onClick(cx));
  }

  /** An icon control of the window: a press on it neither drags the window nor reaches the row under it. */
  windowIcon(t, id, name, tooltip, onClick) {
    return this.iconButton(t, id, icon(name), tooltip, (cx) => {
      cx.stop_propagation();
      onClick(cx);
    }).on_mouse_down("left", (_event, cx) => {
      this.takeKeyboard();
      cx.stop_propagation();
    });
  }

  /** Wakes a sleeping thread with an owner steer, then focuses its terminal once it is live. */
  wake(id, cx) {
    if (this.waking.has(id) || this.acting) return;
    this.waking.add(id);
    this.act(id, ["thread", "steer", id, "--request", REOPEN], cx);
    cx.spawn(async (cx) => {
      const until = Date.now() + WAKE_MS;
      let terminal = null;
      while (!this.closed && !this.problems.has(id) && Date.now() < until && !(terminal = liveTerminal(id))) await cx.sleep(500);
      this.waking.delete(id);
      if (this.closed) return;
      if (terminal) run("pane.focus", { terminal: terminal.address });
      else if (!this.problems.has(id)) this.problems.set(id, TEXT.noPane);
      cx.notify();
    });
  }

  button(t, id, label, primary, onClick) {
    return this.control(h_flex().id(id), t, label, onClick)
      .h(26)
      .px(10)
      .flex_none()
      .items_center()
      .rounded(7)
      .border_1()
      .border_color(primary ? t.solid : t.input)
      .bg(primary ? t.solid : t.raised)
      .text_color(primary ? t.solid_foreground : t.foreground)
      .when(Boolean(this.acting), (el) => el.opacity(0.5))
      .hover((s) => s.opacity(0.88))
      .child(label);
  }

  group(t, title) {
    return div().pt(8).pb(2).text_size(11.5).font_semibold().text_color(t.dim).child(title);
  }

  card(t, id) {
    return v_flex().id(id).flex_none().p(10).gap(6).rounded(8).bg(t.raised).border_1().border_color(t.border);
  }

  source(t, title, age) {
    return h_flex().gap(8).text_size(11.5).text_color(t.muted).child(div().flex_1().min_w(0).truncate().child(title)).when(Boolean(age), (el) => el.child(div().flex_none().child(age)));
  }

  problem(t, id) {
    return div().id(`problem-${id}`).text_size(11.5).text_color(t.blocked).child(this.problems.get(id));
  }

  commands(t, need) {
    return v_flex().text_size(11.5).text_color(t.muted).children(commandsOf(need).map((line) => div().child(line)));
  }

  questionCard(t, need) {
    const { topic, item } = need;
    const reply = this.replies.get(item.id);
    const [title, subject] = needText(need);
    const advice = item.recommendedText ?? item.options?.find((option) => option.key === item.recommended)?.label;
    return this.card(t, `question-${item.id}`)
      .child(this.source(t, title, topic.age))
      .child(div().child(subject))
      .when(Boolean(advice), (el) => el.child(div().text_color(t.muted).child(TEXT.recommended(advice))))
      .when(Boolean(reply), (el) => el
        .when(item.options.length > 0, (box) => box.child(h_flex().flex_wrap().gap(6).children(item.options.map((option) => this.button(t, `option-${item.id}-${option.key}`, option.label, option.key === item.recommended,
          (cx) => this.act(item.id, ["answer-question", item.id, `--key=${option.key}`, `--seen=${item.seen}`], cx))))))
        .child(h_flex().gap(6).items_center()
          .child(div().id(`reply-${item.id}`).flex_1().min_w(0).on_mouse_down("left", (_event, cx) => cx.stop_propagation())
            .child(Input.new(reply.input).h(28).px(8).rounded(7).border_1().border_color(t.input).bg(t.background).text_color(t.foreground)))
          .child(this.button(t, `send-${item.id}`, TEXT.send, true, (cx) => this.sendReply(item.id, cx)))))
      .when(!reply, (el) => el.child(this.commands(t, need)))
      .when(this.problems.has(item.id), (el) => el.child(this.problem(t, item.id)));
  }

  proposalCard(t, need) {
    const { topic, item } = need;
    const { id } = item;
    const proposal = topic.proposal;
    const ready = typeof proposal?.args === "string";
    const [title, subject] = needText(need);
    return this.card(t, `proposal-${id}`)
      .child(this.source(t, title, topic.age))
      .child(div().child(subject))
      .when(Boolean(proposal), (el) => el.child(div().text_color(t.muted).child(proposal.tool)))
      .when(ready, (el) => el
        .child(v_flex().id(`args-${id}`).max_h(140).overflow_y_scrollbar().text_size(11.5).text_color(t.muted).children(proposal.args.split("\n").map((line) => div().child(line))))
        .child(this.rejecting === id
          ? h_flex().flex_wrap().gap(6).children(Object.entries(TEXT.reasons).map(([reason, label]) => this.button(t, `reject-${id}-${reason}`, label, false,
            (cx) => this.act(id, ["reject", id, "--reason", reason], cx))))
          : h_flex().gap(6)
            .child(this.button(t, `approve-${id}`, TEXT.approve, true, (cx) => this.act(id, ["approve", id], cx)))
            .child(this.button(t, `reject-${id}`, TEXT.reject, false, (cx) => { this.rejecting = id; cx.notify(); }))))
      .when(!ready, (el) => el.child(this.commands(t, need)))
      .when(this.problems.has(id), (el) => el.child(this.problem(t, id)));
  }

  otherCard(t, need) {
    const [title, subject] = needText(need);
    return this.card(t, `other-${need.item.id}`)
      .child(this.source(t, title, need.topic.age))
      .child(div().child(subject))
      .child(this.commands(t, need));
  }

  prRow(t, id, row, fact, hot) {
    return this.control(h_flex().id(id), t, `#${row.number} ${row.repo}`, (cx) => cx.open_url(prUrl(row)))
      .flex_none()
      .h(28)
      .px(8)
      .gap(8)
      .items_center()
      .rounded(7)
      .hover((s) => s.bg(t.hover))
      .child(div().flex_1().min_w(0).truncate().child(`#${row.number} ${row.repo.split("/").at(-1)} · ${row.title}`))
      .child(div().flex_none().max_w(220).truncate().text_size(11.5).text_color(t.muted).child(fact))
      .when(hot, (el) => el.child(div().text_color(t.blocked).child("●")));
  }

  /** What the board read cut, so nothing is hidden without a word. */
  more(t, id, count) {
    return count > 0 ? [div().id(`more-${id}`).px(8).text_color(t.muted).child(TEXT.hidden(count))] : [];
  }

  yoursTab(t, data, query) {
    const needs = needsOf(data).filter((need) => matches(query, ...needText(need)));
    const asked = needs.filter(({ item }) => item.kind === "question" || item.kind === "proposal");
    const flagged = flaggedPrs(data);
    const prs = flagged.filter((row) => prMatches(query, row));
    const reviews = (data.prs?.requests ?? []).filter((row) => prMatches(query, row));
    const others = needs.filter((need) => !asked.includes(need));
    const hidden = query ? 0 : data.hidden ?? 0;
    const morePrs = query ? 0 : (data.prs?.forYou ?? 0) - flagged.length;
    if (!query && !barText(data).hot) {
      return [v_flex().items_center().pt(60).gap(4).text_color(t.muted).child(TEXT.empty).child(div().text_size(11.5).child(TEXT.alone(activeThreads(data))))];
    }
    return [
      ...(asked.length ? [this.group(t, TEXT.groups.questions)] : []),
      ...asked.map((need) => (need.item.kind === "question" ? this.questionCard(t, need) : this.proposalCard(t, need))),
      ...(prs.length || morePrs > 0 ? [this.group(t, TEXT.groups.prs)] : []),
      ...prs.map((row) => this.prRow(t, `yours-${row.repo}-${row.number}`, row, row.fact, false)),
      ...this.more(t, "prs", morePrs),
      ...(reviews.length ? [this.group(t, TEXT.groups.reviews)] : []),
      ...reviews.map((row) => this.prRow(t, `yours-${row.repo}-${row.number}`, row, row.author, false)),
      ...(others.length || hidden ? [this.group(t, TEXT.groups.others)] : []),
      ...others.map((need) => this.otherCard(t, need)),
      ...this.more(t, "needs", hidden),
    ];
  }

  prsTab(t, data, query) {
    const of = (...keys) => (data.prs?.groups ?? []).filter((group) => keys.includes(group.key)).flatMap((group) => group.items ?? []);
    const groups = [
      ["review", (data.prs?.requests ?? []).map((row) => ({ ...row, fact: row.author }))],
      ["blocked", of("blocked")],
      ["feedback", of("feedback")],
      ["merge", of("merge")],
      ["waiting", of("announce", "waiting", "progress")],
    ].map(([key, rows]) => [key, rows.filter((row) => prMatches(query, row))]).filter(([, rows]) => rows.length);
    const shown = groups.flatMap(([key, rows]) => [this.group(t, TEXT.prGroups[key]), ...rows.map((row) => this.prRow(t, `pr-${row.repo}-${row.number}`, row, row.fact, key === "review" || row.forYou === true))]);
    if (query) return shown;
    const cut = (data.prs?.groups ?? []).reduce((sum, group) => sum + Math.max(0, group.count - (group.items ?? []).length), 0);
    const notes = (data.prs?.notes ?? []).map((note) => div().text_size(11.5).text_color(t.muted).child(note));
    if (!groups.length && !cut) return [div().pt(60).text_color(t.muted).child(TEXT.noPr), ...notes];
    return [...shown, ...this.more(t, "groups", cut), ...notes];
  }

  /** What a thread row shows after its slug. */
  threadFacts(member) {
    const state = this.waking.has(member.id) ? TEXT.waking : member.state === "sleeping" ? TEXT.asleep : null;
    return [member.pr && `#${member.pr.number}`, state, member.note ?? member.fact].filter(Boolean).join(" · ");
  }

  threadRow(t, member) {
    const { id } = member;
    const terminal = liveTerminal(id);
    const asleep = member.state === "sleeping";
    const waking = this.waking.has(id);
    const open = terminal ? () => run("pane.focus", { terminal: terminal.address }) : asleep && !waking ? (cx) => this.wake(id, cx) : null;
    const closing = this.closing === id;
    const tools = closing || this.hovered === id;
    const row = h_flex().id(`thread-${id}`).on_hover((on, cx) => {
      if (on) this.hovered = id;
      else if (this.hovered === id) this.hovered = null;
      cx.notify();
    });
    return [
      (open ? this.control(row, t, member.slug, open).hover((s) => s.bg(t.hover)) : row)
        .flex_none()
        .h(26)
        .pl(26)
        .pr(4)
        .gap(8)
        .items_center()
        .rounded(7)
        .child(div().flex_none().max_w(220).truncate().child(member.slug))
        .child(div().flex_1().min_w(0).truncate().text_size(11.5).text_color(t.muted).child(this.threadFacts(member)))
        .when(tools && !closing && member.state === "working" && Boolean(terminal), (el) => el.child(this.windowIcon(t, `sleep-${id}`, "moon", TEXT.sleep, (cx) => this.act(id, ["thread", "sleep", id], cx))))
        .when(tools && !closing, (el) => el.child(this.windowIcon(t, `resolve-${id}`, "circle-check", TEXT.resolve, (cx) => { this.closing = id; cx.notify(); })))
        .when(closing, (el) => el.child(h_flex().flex_none().gap(6).children(Object.entries(TEXT.outcomes).map(([reason, label]) => this.button(t, `resolve-${id}-${reason}`, label, false, (cx) => {
          cx.stop_propagation();
          this.act(id, ["thread", "resolve", id, "--reason", reason], cx);
        }))))),
      ...(this.problems.has(id) ? [this.problem(t, id).pl(26)] : []),
    ];
  }

  workTab(t, data, query) {
    const projects = new Map();
    for (const member of membersOf(data).filter((item) => !over(item))) projects.set(member.project, [...(projects.get(member.project) ?? []), member]);
    const more = query ? [] : this.more(t, "threads", data.moreLive ?? 0);
    if (!projects.size && !more.length) return query ? [] : [div().pt(60).text_color(t.muted).child(TEXT.noThread)];
    const shown = new Map([...projects].map(([project, members]) => [project, members.filter((member) => matches(query, project, member.slug, this.threadFacts(member)))]));
    // A thread the query hides closes its Terminé / Abandonné choice.
    if (query && ![...shown.values()].flat().some((member) => member.id === this.closing)) this.closing = null;
    return [...projects].filter(([project]) => shown.get(project).length).flatMap(([project, members]) => {
      const waiting = (word) => members.filter((member) => member.pr?.waiting === word).length;
      const [merge, red] = [waiting("approved, waiting for a merge"), waiting("checks failed")];
      const prs = members.filter((member) => member.pr).length;
      const facts = [plural(members.length, "thread"), prs && `${prs} PR`, merge && `${merge} ${TEXT.merge}`, red && `${red} ${TEXT.red}`].filter(Boolean).join(" · ");
      const key = `work:${project}`;
      const folded = !query && this.fold(key);
      return [
        this.control(h_flex().id(key), t, `${project}, ${facts}`, (cx) => this.toggle(key, cx))
          .flex_none()
          .h(28)
          .px(8)
          .gap(8)
          .items_center()
          .rounded(7)
          .hover((s) => s.bg(t.hover))
          .child(svg(icon(folded ? "chevron-right" : "chevron-down")).size(11).flex_none().text_color(t.dim))
          .child(div().flex_1().min_w(0).truncate().font_semibold().child(project))
          .child(div().flex_none().text_size(11.5).text_color(t.muted).child(facts)),
        ...(folded ? [] : shown.get(project).flatMap((member) => this.threadRow(t, member))),
      ];
    }).concat(more);
  }

  window(t) {
    const data = this.data?.ok ? this.data : null;
    const tabs = { yours: this.yoursTab, prs: this.prsTab, work: this.workTab };
    const counts = data ? {
      yours: countsOf(data).reduce((sum, [, count]) => sum + count, 0),
      prs: (data.prs?.requests?.length ?? 0) + (data.prs?.groups ?? []).reduce((sum, group) => sum + (group.count ?? 0), 0),
      work: activeThreads(data),
    } : {};
    const query = this.search.value().trim().toLowerCase();
    const rows = data ? tabs[this.tab].call(this, t, data, query) : this.loaded ? [div().pt(60).text_color(t.blocked).child(this.data?.error === "format" ? TEXT.format : TEXT.unread)] : [];
    const body = query && data && !rows.length ? [div().id("no-match").pt(60).text_color(t.muted).child(TEXT.noMatch)] : rows;
    return v_flex()
      .id("window")
      .track_focus(this.handle)
      .on_mouse_down("left", () => this.takeKeyboard())
      .on_key_down((event, cx) => {
        if (event.key !== "escape") return;
        cx.stop_propagation();
        if (!this.search.value()) return closeOverlay(this.overlay);
        this.search.set_value("");
        cx.notify();
      })
      .size_full()
      .min_h(0)
      .bg(t.popover)
      .text_size(13)
      .text_color(t.foreground)
      .child(h_flex().h(40).flex_none().px(12).gap(4).items_center().border_b(1).border_color(t.border)
        .children(Object.entries(TEXT.tabs).map(([key, label]) => this.control(h_flex().id(`tab-${key}`), t, label, (cx) => { this.tab = key; cx.notify(); })
          .h(28)
          .px(9)
          .items_center()
          .rounded(7)
          .text_size(12.5)
          .when(this.tab === key, (el) => el.bg(t.selected))
          .text_color(this.tab === key ? t.foreground : t.muted)
          .hover((s) => s.bg(t.hover))
          .child(counts[key] ? `${label} (${counts[key]})` : label)))
        .child(div().id("search").flex_1().min_w(0).px(8).on_mouse_down("left", (_event, cx) => { this.takeKeyboard(); cx.stop_propagation(); })
          .child(Input.new(this.search).h(28).px(8).rounded(7).border_1().border_color(t.input).bg(t.background).text_size(12).text_color(t.foreground)))
        .child(div().text_size(11.5).text_color(t.dim).child(keys().find((binding) => binding.action === "mod.open:fleet")?.keys ?? ""))
        .when(this.stale(), (el) => el.child(div().id("window-stale").text_size(11.5).text_color(t.blocked).child(TEXT.stale)))
        .child(this.windowIcon(t, "window-close", "x", TEXT.close, () => closeOverlay(this.overlay))))
      .child(v_flex().id("window-body").flex_1().min_h(0).px(12).pb(12).gap(6).overflow_y_scrollbar().children(body));
  }

  render() {
    const t = theme();
    if (this.overlay) return this.window(t);
    return props()?.view === "bar" ? this.bar(t) : this.spacesSidebar(t);
  }
}
