import { View, div, svg } from "gpui-kit";
import { v_flex, h_flex } from "gpui-base";
import { appHome, exec, layout, nextCommand, notify, openOverlay, readTextFile, run, shared, setShared, spaces, terminals, theme } from "herdr";

const POLL_MS = 5000;
const READ_MS = 2500;
const RESERVATION_MS = 3000;
const STALE_MS = 30000;
const FOLDED = ["space-group:others"];
const STEPS = { triage: "Ticket", progress: "Code", checks: "CI", review: "Review", done: "Merge" };

const icon = (name) => `mods/fleet/${name}.svg`;
const boardKey = (config) => `fleet-feed:${JSON.stringify([config.bin, Object.entries(config.env ?? {}).sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0)])}`;
const prUrl = (row) => `https://github.com/${row.repo}/pull/${row.number}`;
const stepWord = (stage) => STEPS[stage] ?? null;

/** PR URLs the board flags for the owner. */
function flaggedPrs(data) {
  return new Set((data?.prs?.groups ?? []).flatMap((group) => group.items ?? []).filter((row) => row.forYou === true).map(prUrl));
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

/** Herdr's rail rule (its `spaces` mod): a sidebar narrower than this draws compact cells. */
const RAIL_PX = 160;

const MARK = { ansi6: "#22a99a", ansi3: "#e3814f", ansi4: "#5b8def", ansi5: "#8b7cf6", ansi2: "#3fae6a", ansi1: "#d9649a" };
const NEW_SPACE_ICON = "mods/workspace-chrome/plus.svg";

/** Dark initials on a light or mid fill, white on a dark one (WCAG relative luminance, 0.18 split). */
function inkOn(fill) {
  const hex = /^#([0-9a-f]{6})$/i.exec(fill)?.[1];
  if (!hex) return "#ffffff";
  const [r, g, b] = [0, 2, 4].map((at) => parseInt(hex.slice(at, at + 2), 16) / 255).map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.18 ? "#111318" : "#ffffff";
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
 *  thread needs you too when its own PR is in `flagged`, and shows failed when
 *  its member failed. */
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
    const row = { space, kind: "other", title: space.name, status: needs ? "needs" : space.status ?? null, member: null };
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
    if (row.member?.pr && flagged.has(row.member.pr.url)) row.status = "needs";
    else if (row.status !== "needs" && (row.member?.state === "failed" || row.member?.stage === "failed")) row.status = "failed";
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

function decisionsOf(topic) {
  if (topic.decisions.length) return topic.decisions;
  return [{ kind: topic.kind, id: topic.id, label: topic.excerpt ?? topic.fact }];
}

export default class Fleet extends View {
  init(props, cx) {
    this.handle = cx.focus_handle();
    this.config = null;
    this.loaded = false;
    this.raw = "";
    this.data = null;
    this.problem = null;
    this.lastGood = 0;
    this.failures = 0;
    this.shownStale = false;
    this.folds = stored("folds", {});
    this.renamed = new Set();
    this.refresh(cx);
    cx.spawn(async () => {
      for (;;) {
        if ((await nextCommand()) === "focus") this.handle.focus();
      }
    });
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
          this.problem = null;
          this.lastGood = 0;
          this.failures = 0;
          this.boardReceipt = null;
        }
        this.config = config;
        if (!config) return;
        const result = await this.readBoard(cx);
        if (!result) return;
        nextPoll = result.startedAt + POLL_MS;
        const { raw } = result;
        const data = JSON.parse(raw);
        good = data.ok === true;
        if (!good) {
          if (this.boardReceipt !== result.token) changed = this.failed(raw, data) || changed;
        } else if (raw !== this.raw) {
          this.raw = raw;
          this.data = data;
          changed = true;
        }
        this.boardReceipt = result.token;
        if (good) {
          changed = Boolean(this.problem) || changed;
          this.problem = null;
          this.lastGood = result.at;
          this.failures = 0;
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

  /** Keep the last successful fetch and show the latest failure separately. */
  failed(raw, data) {
    this.failures += 1;
    const changed = Boolean(this.data?.ok) || raw !== this.raw;
    this.problem = data;
    if (!this.data?.ok) {
      this.raw = raw;
      this.data = data;
    }
    return changed;
  }

  stale() {
    return Boolean(this.data?.ok) && Date.now() - this.lastGood > STALE_MS;
  }

  alertUncovered(data) {
    // The daemon covers questions and events; effects and trust still need an alert.
    const needs = new Map(data.stages.filter((stage) => stage.stage === "needs").flatMap((stage) => stage.topics.flatMap((topic) => decisionsOf(topic)
      .filter((item) => ["proposal", "unknown", "trust"].includes(item.kind))
      .map((item) => [`${item.kind}:${item.id}`, { ...item, project: topic.name }]))));
    const ids = [...needs.keys()];
    const key = `fleet-needs-notified:${this.config.env?.FLEET_DATA_DIR ?? this.config.bin}`;
    const previous = shared(key);
    const at = Date.parse(data.at ?? "") || 0;
    const now = Date.now();
    if (previous && at < previous.at && previous.at <= now + 60_000) return;
    const seen = { ...(previous?.seen ?? {}) };
    const fresh = ids.filter((id) => !(id in seen));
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
    if (previous && (fresh.length > 0 || hidden > previous.hidden)) {
      const count = fresh.length + Math.max(0, hidden - previous.hidden);
      const trust = fresh.map((id) => needs.get(id)).filter((item) => item.kind === "trust").map((item) => `trust ${item.project}: cd ${shellWord(item.id)} && claude, accept once`);
      const body = [`${count} new ${count === 1 ? "action needs" : "actions need"} you. See fleet topo; act with fleet approve, reject or settle.`, ...trust].join("\n");
      notify({ title: "fleet", body, level: "warning" });
    }
  }

  fold(key) {
    return this.folds[key] ?? FOLDED.includes(key);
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
      .rounded(6)
      .text_color(t.muted)
      .cursor_pointer()
      .hover((s) => s.bg(t.hover).text_color(t.foreground))
      .on_click((_event, cx) => onClick(cx))
      .accessibility_label(tooltip)
      .tooltip(tooltip)
      .child(svg(name).size(15));
  }


  heading(t, key, title, count, color, foldable) {
    const folded = foldable && this.fold(key);
    return h_flex()
      .id(`heading-${key}`)
      .h(22)
      .gap(6)
      .items_center()
      .text_size(11.5)
      .font_semibold()
      .text_color(color)
      .when(foldable, (el) => this.press(el, t, `${title}, ${folded ? "folded" : "open"}`, (cx) => this.toggle(key, cx)).cursor_pointer().on_click((_event, cx) => this.toggle(key, cx)))
      .when(foldable, (el) => el.child(svg(icon(folded ? "chevron-right" : "chevron-down")).size(11).flex_none().text_color(t.dim)))
      .child(title)
      .when(count !== null, (el) => el.child(div().text_color(t.dim).child(String(count))))
      .child(div().flex_1().h(1).bg(t.border));
  }

  close() {
    this.closed = true;
    this.pollTimer?.cancel();
    if (this.fetching && shared(this.fetching.key)?.token === this.fetching.token) setShared(this.fetching.key, null);
  }

  /** Board members by thread id while the board is fresh: a stale board shows no PRs. */
  boardMembers() {
    if (!this.data?.ok || this.stale()) return new Map();
    return new Map((this.data.stages ?? []).flatMap((stage) => stage.topics.flatMap((topic) => topic.members ?? [])).map((member) => [member.id, member]));
  }

  selectSpace(space) {
    run("space.select", { id: space.id });
  }

  spaceMenu(space) {
    openOverlay({ mod: "menu", kind: "popup", width: 200, height: 260, props: { tab: "space", target: { id: space.id } } });
  }

  spaceStatus(t, row) {
    const label = { needs: "needs you", failed: "failed", working: "working", done: "done" }[row.status];
    const cell = div().id(`space-status-${row.space.id}`).w(12).flex_none().flex().justify_center().when(Boolean(label), (el) => el.tooltip(label));
    if (row.status === "working") return cell.child(svg(icon("spinner")).size(10).text_color(t.working).spin(900));
    const color = { needs: t.blocked, failed: t.ansi1 ?? t.blocked, done: t.done }[row.status];
    return cell.when(Boolean(color), (el) => el.text_color(color).child("●"));
  }

  spaceAvatar(t, space) {
    const stored = shared("space.colors")?.[space.id];
    const color = typeof stored === "string" ? stored : "ansi6";
    const fill = color.startsWith("#") ? color : MARK[color] ?? t[color] ?? t.accent;
    return h_flex().size(18).flex_none().rounded(5).bg(fill).items_center().justify_center().text_size(11).font_bold().text_color(inkOn(fill)).child([...space.name][0]?.toUpperCase() ?? "?");
  }

  spaceRow(t, row) {
    const { space } = row;
    const thread = row.kind === "thread";
    const pr = row.member?.pr;
    const step = thread ? stepWord(row.member?.stage) : null;
    return this.press(h_flex().id(`space-${space.id}`), t, `Select ${space.name}`, () => this.selectSpace(space))
      .h(thread ? 28 : 30)
      .flex_none()
      .px(8)
      .gap(8)
      .items_center()
      .rounded(8)
      .cursor_pointer()
      .when(space.active, (el) => el.bg(t.selected))
      .when(!space.active, (el) => el.hover((s) => s.bg(t.hover)))
      .on_click(() => this.selectSpace(space))
      .on_mouse_down("right", () => this.spaceMenu(space))
      .child(thread ? div().w(18).flex_none().text_color(t.dim).child("↳") : this.spaceAvatar(t, space))
      .child(div().id(`space-name-${space.id}`).flex_1().min_w(0).truncate().text_color(space.active ? t.foreground : t.muted)
        .tooltip([space.name, pr && `#${pr.number} ${pr.state?.toLowerCase() ?? ""}`.trim()].filter(Boolean).join(" · ")).child(row.title))
      .when(Boolean(step), (el) => el.child(div().id(`space-step-${space.id}`).flex_none().text_size(11).text_color(t.dim).child(step)))
      .child(this.spaceStatus(t, row));
  }

  spaceCell(t, row) {
    const { space } = row;
    return h_flex().flex_none().justify_center().child(this.press(h_flex().id(`space-${space.id}`), t, `Select ${space.name}`, () => this.selectSpace(space))
      .relative()
      .w(32)
      .h(26)
      .rounded(6)
      .justify_center()
      .items_center()
      .when(space.active, (el) => el.bg(t.selected))
      .when(!space.active, (el) => el.hover((s) => s.bg(t.hover)))
      .tooltip(space.name)
      .on_click(() => this.selectSpace(space))
      .on_mouse_down("right", () => this.spaceMenu(space))
      .child(div().text_color(space.active ? t.foreground : t.muted).child([...space.name][0]?.toUpperCase() ?? "?"))
      .child(div().absolute().right(0).child(this.spaceStatus(t, row))));
  }

  spacesSidebar(t) {
    const groups = fleetSpaces(spaces(), terminals(), this.boardMembers(), flaggedPrs(this.data));
    const rail = (layoutNode(layout(), "sidebar")?.size?.px ?? Infinity) < RAIL_PX;
    const body = rail
      ? groups.flatMap((group) => group.rows.map((row) => this.spaceCell(t, row)))
      : groups.flatMap((group) => {
        const key = `space-group:${group.key}`;
        const needs = group.rows.filter((row) => row.status === "needs").length;
        return [this.heading(t, key, group.title, needs || null, needs ? t.blocked : t.dim, true), ...(this.fold(key) ? [] : group.rows.map((row) => this.spaceRow(t, row)))];
      });
    return v_flex()
      .id("root")
      .track_focus(this.handle)
      .size_full()
      .min_h(0)
      .bg(t.chrome)
      .text_size(13)
      .text_color(t.foreground)
      .child(h_flex().h(31).flex_none().items_center().text_size(11.5).text_color(t.dim)
        .when(rail, (el) => el.justify_center())
        .when(!rail, (el) => el.pl(16).pr(10).justify_between().child("Spaces"))
        .child(this.iconButton(t, "space-new", NEW_SPACE_ICON, "New space", () => run("space.new"))))
      .child(v_flex().id("space-list").flex_1().min_h(0).px(rail ? 0 : 8).pb(14).gap(2).overflow_y_scrollbar().children(body));
  }

  render() {
    return this.spacesSidebar(theme());
  }
}
