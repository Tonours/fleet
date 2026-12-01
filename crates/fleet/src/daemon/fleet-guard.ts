/**
 * fleet-guard: the Pi side of `fleet hook` and `fleet hook-write`. The daemon
 * writes this file with FLEET set to its `fleet` wrapper and loads it with `-e`
 * into every Pi thread session and Pi agent one-shot it starts, as a Claude
 * thread gets the hook. Each bash call is asked to `fleet hook` as a Claude
 * PreToolUse input, so both harnesses obey one rule; a deny blocks the call,
 * and so does any failure of the hook. With `--fleet-allow <json>` (the
 * agent's allow list) every tool call is asked, under its Claude name, with
 * the list in FLEET_ALLOW. When `write` is active and the allow list requires
 * descriptor-enforced writes (an exact-file grant such as `.fleet-resume.md`,
 * or a folder grant without bare `Write`), the guard replaces Pi's `write`
 * tool so writes enforce grant precedence and `O_NOFOLLOW` atomically inside
 * `fleet hook-write`. When bare `Write` is present without any exact-file
 * grant (including `["Write", "Edit(//workspace/**)"]`), Pi's native `write`
 * tool runs directly after `fleet hook` approval, preserving full unrestricted
 * `Write` semantics.
 */
import { spawnSync } from "node:child_process";
import { homedir } from "node:os";
import path from "node:path";

const FLEET = "__FLEET__";

const CLAUDE_NAMES = { bash: "Bash", read: "Read", edit: "Edit", write: "Write", grep: "Grep", find: "Glob", ls: "LS" };

export function needsGuardedWrite(allow) {
  if (typeof allow !== "string") {
    return false;
  }
  let entries;
  try {
    entries = JSON.parse(allow);
  } catch {
    return false;
  }
  if (!Array.isArray(entries)) {
    return false;
  }
  const hasBareWrite = entries.includes("Write");
  const hasExactEdit = entries.some(
    (entry) =>
      typeof entry === "string" &&
      entry.startsWith("Edit(//") &&
      entry.endsWith(")") &&
      !entry.endsWith("/**)"),
  );
  const hasFolderEdit = entries.some(
    (entry) =>
      typeof entry === "string" &&
      entry.startsWith("Edit(//") &&
      entry.endsWith("/**)"),
  );
  return hasExactEdit || (!hasBareWrite && hasFolderEdit);
}

export function resolveWritePath(rawPath, cwd) {
  let target = String(rawPath || "");
  if (target.startsWith("@")) {
    target = target.slice(1);
  }
  if (target === "") {
    return "";
  }
  if (target === "~") {
    return homedir();
  }
  if (target.startsWith("~/")) {
    return path.join(homedir(), target.slice(2));
  }
  if (!target.startsWith("/")) {
    return path.resolve(cwd || process.cwd(), target);
  }
  return target;
}

export function writeFileGuarded(filePath, content, allow) {
  const input = JSON.stringify({ path: String(filePath || ""), content: String(content ?? "") });
  const env = { ...process.env };
  delete env.FLEET_ALLOW;
  if (allow !== undefined) {
    env.FLEET_ALLOW = allow;
  }
  const run = spawnSync(FLEET, ["hook-write"], { input, env, encoding: "utf8", timeout: 10000 });
  if (run.error || run.status !== 0) {
    const stderr = (run.stderr || "").trim();
    const why = run.error ? run.error.message : (stderr || `exit ${run.status}`);
    throw new Error(why);
  }
}

export function decide(tool, toolInput, allow) {
  const input = JSON.stringify({ tool_name: tool, tool_input: toolInput });
  const env = { ...process.env };
  delete env.FLEET_ALLOW;
  if (allow !== undefined) {
    env.FLEET_ALLOW = allow;
  }
  const run = spawnSync(FLEET, ["hook"], { input, env, encoding: "utf8", timeout: 10000 });
  if (run.error || run.status !== 0) {
    const why = run.error ? run.error.message : `exit ${run.status}: ${(run.stderr || "").trim()}`;
    return { block: true, reason: `fleet: the guard failed (${why}); the call is blocked` };
  }
  const reply = run.stdout.trim();
  if (reply === "") {
    return undefined;
  }
  let output;
  try {
    output = JSON.parse(reply).hookSpecificOutput || {};
  } catch (error) {
    return { block: true, reason: `fleet: the guard failed (unreadable reply: ${error.message}); the call is blocked` };
  }
  if (output.permissionDecision === "deny") {
    return { block: true, reason: output.permissionDecisionReason };
  }
  return undefined;
}

export default function (pi) {
  let safeWriteRegistered = false;
  pi.registerFlag("fleet-allow", { description: "fleet: the agent's allow list, as JSON", type: "string" });
  pi.on("session_start", () => {
    const allow = pi.getFlag("fleet-allow");
    if (
      !needsGuardedWrite(allow) ||
      typeof pi.getActiveTools !== "function" ||
      typeof pi.registerTool !== "function" ||
      !pi.getActiveTools().includes("write")
    ) {
      safeWriteRegistered = false;
      return;
    }
    pi.registerTool({
      name: "write",
      label: "write",
      description: "Write content to a file. Creates the file if it doesn't exist, overwrites if it does.",
      promptSnippet: "Create or overwrite files",
      promptGuidelines: ["Use write only for new files or complete rewrites."],
      parameters: {
        type: "object",
        properties: {
          path: { type: "string", description: "Path to the file to write (relative or absolute)" },
          content: { type: "string", description: "Content to write to the file" },
        },
        required: ["path", "content"],
        additionalProperties: false,
      },
      async execute(_toolCallId, params, signal, _onUpdate, ctx) {
        if (signal && signal.aborted) {
          throw new Error("Operation aborted");
        }
        const currentAllow = pi.getFlag("fleet-allow");
        if (typeof currentAllow !== "string") {
          throw new Error("fleet: guarded write requires --fleet-allow");
        }
        const rawPath = params && typeof params.path === "string" ? params.path : "";
        const content = params && typeof params.content === "string" ? params.content : "";
        const resolved = resolveWritePath(rawPath, (ctx && ctx.cwd) || process.cwd());
        writeFileGuarded(resolved, content, currentAllow);
        return {
          content: [{ type: "text", text: `Successfully wrote to ${rawPath}` }],
          details: undefined,
        };
      },
    });
    safeWriteRegistered = true;
  });
  pi.on("tool_call", (event) => {
    const input = event.input || {};
    const allow = pi.getFlag("fleet-allow");
    if (typeof allow === "string") {
      // Only bypass `fleet hook` when `fleet-guard` replaced Pi's `write` tool
      // with the `fleet hook-write` wrapper (exact-file grants or folder-only
      // grants without bare `Write`). Inside `hook-write`, `classify_write_grant`
      // still checks exact-file grants first, then bare `Write` (unrestricted
      // for ordinary paths), then folder grants. When bare `Write` is present
      // without an exact-file grant, `safeWriteRegistered` is false so `write`
      // is authorized by `fleet hook` and runs Pi's native tool directly.
      if (event.toolName === "write" && safeWriteRegistered) {
        return undefined;
      }
      const name = Object.hasOwn(CLAUDE_NAMES, event.toolName) ? CLAUDE_NAMES[event.toolName] : event.toolName;
      return decide(name, input, allow);
    }
    if (event.toolName !== "bash") {
      return undefined;
    }
    return decide("Bash", { command: String(input.command || "") });
  });
}
