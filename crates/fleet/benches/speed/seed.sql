-- Synthetic rows with the row counts and mean text sizes of the owner's
-- database on 2026-12-21, after 26 days of use. No production text.
PRAGMA foreign_keys = OFF;
BEGIN;
CREATE TEMP TABLE n(i INTEGER PRIMARY KEY);
INSERT INTO n WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM c WHERE i < 16000) SELECT i FROM c;
CREATE TEMP TABLE clock(rows INTEGER, i INTEGER, at TEXT, ms INTEGER, PRIMARY KEY (rows, i));
INSERT INTO clock
  SELECT s.rows, n.i,
    strftime('%Y-%m-%dT%H:%M:%fZ', 'now', printf('-%.3f seconds', 2246400.0 * (s.rows - n.i + 1) / s.rows)),
    CAST((julianday('now') - 2440587.5) * 86400000 - 2246400000.0 * (s.rows - n.i + 1) / s.rows AS INTEGER)
  FROM (SELECT 129 AS rows UNION SELECT 4017 UNION SELECT 393 UNION SELECT 536 UNION SELECT 2579
    UNION SELECT 358 UNION SELECT 60 UNION SELECT 881 UNION SELECT 278 UNION SELECT 335
    UNION SELECT 1778 UNION SELECT 494 UNION SELECT 1620 UNION SELECT 372 UNION SELECT 8743
    UNION SELECT 2025 UNION SELECT 7544 UNION SELECT 50 UNION SELECT 69 UNION SELECT 7 UNION SELECT 40) s
  JOIN n ON n.i <= s.rows;

INSERT INTO thread_steps(thread, kind, value, at)
  SELECT 't' || (1 + i % 129), CASE WHEN i % 11 THEN 'stage' ELSE 'wait' END,
    CASE WHEN i % 22 = 0 THEN 'open' WHEN i % 11 = 0 THEN 'closed'
      WHEN i % 3 = 0 THEN 'checks' WHEN i % 3 = 1 THEN 'review' ELSE 'progress' END, at
  FROM clock WHERE rows = 2025 AND i <= 714;

-- 99 resolved threads, then 29 asleep on an open PR, then 1 at work.
INSERT INTO threads(id, project, slug, repo, branch, base, dir, task, state, created_by, prepared_at, created_at, updated_at,
    pr_number, pr_url, pr_state, pr_waiting, slept_at, resolution, resolved_at, kind, harness, step, note, session_id)
  SELECT 't' || i, 'p1', 'topic-' || i, '/srv/app', 'feat/topic-' || i, 'main', '/srv/threads/p1/t' || i,
    'Topic ' || i || char(10) || substr(hex(zeroblob(1000)), 1, 1850),
    CASE WHEN i <= 99 THEN 'resolved' WHEN i <= 128 THEN 'sleeping' ELSE 'working' END,
    'owner', at, at, at, i, 'https://github.com/acme/app/pull/' || i,
    CASE WHEN i <= 99 THEN 'MERGED' ELSE 'OPEN' END,
    CASE WHEN i <= 99 THEN NULL WHEN i <= 105 THEN 'approved, waiting for a merge' WHEN i <= 118 THEN 'awaiting review'
      WHEN i <= 120 THEN 'changes requested' WHEN i <= 124 THEN 'checks failed' ELSE 'checks running' END,
    CASE WHEN i BETWEEN 100 AND 128 THEN at END,
    CASE WHEN i <= 99 THEN 'merged' END, CASE WHEN i <= 99 THEN at END,
    CASE WHEN i % 5 = 0 AND i <= 99 THEN 'discussion' ELSE 'thread' END, 'claude',
    substr(hex(zeroblob(700)), 1, 1390), substr(hex(zeroblob(60)), 1, 95), 's' || (i * 31)
  FROM clock WHERE rows = 129;
INSERT INTO thread_pr_targets(thread, url)
  SELECT id, pr_url FROM threads WHERE pr_number > 98;

INSERT INTO sessions(id, run_id, kind, harness, agent_name, cwd, started_at, ended_at, outcome, exit_code,
    input_tokens, output_tokens, agent, thread, args, ask_id, launch, runtime)
  SELECT 's' || i, (SELECT max(id) FROM daemon_runs), CASE WHEN i % 2 = 0 THEN 'one-shot' ELSE 'pane' END,
    CASE i % 5 WHEN 0 THEN 'pi' WHEN 1 THEN 'codex' ELSE 'claude' END, 'agent-' || i, '/srv/threads/p1/t' || (1 + i % 129),
    at, at, CASE WHEN i % 5 = 0 THEN 'spawn-failed' WHEN i % 2 = 0 THEN 'ok' ELSE 'ended' END, 0,
    20000, 900, CASE WHEN i % 2 = 0 THEN 'alpha' END, 't' || (1 + i % 129),
    substr(hex(zeroblob(200)), 1, 340), substr(hex(zeroblob(60)), 1, 120), substr(hex(zeroblob(200)), 1, 379), 'hc'
  FROM clock WHERE rows = 4017;

INSERT INTO proposals(id, agent, project, chain, digest, session_id, tool, args, summary, preconditions, status, created_at,
    expires_at, decided_at, decided_via, reject_reason, note, settled_at)
  SELECT 'p' || i, 'alpha', 'p1', 'c' || i, printf('%064x', i), 's' || (i * 10), 'linear-comment',
    '{"text":"' || substr(hex(zeroblob(130)), 1, 230) || '"}', substr(hex(zeroblob(60)), 1, 113), '[]',
    CASE WHEN i % 6 = 0 THEN 'rejected' ELSE 'done' END, at, at, at, 'cli',
    CASE WHEN i % 6 = 0 THEN 'other' END, substr(hex(zeroblob(60)), 1, 94), at
  FROM clock WHERE rows = 393;

INSERT INTO ticks(id, agent, trigger, slot, admitted_at, outcome, session_id, ended_at)
  SELECT 'k' || i, 'alpha', 'schedule', at || i, at, 'ok', 's' || (i * 7), at FROM clock WHERE rows = 536;
INSERT INTO interruptions(key, at) SELECT 'question:q' || i, at FROM clock WHERE rows = 2579;

INSERT INTO questions(id, from_thread, project, chain, digest, session_id, text, options, status, created_at, answer_key,
    answer_text, answered_at, delivered_at, escalated_at, escalation, recommended, recommended_text)
  SELECT 'q' || i, 't' || (1 + i % 128), 'p1', 'c' || i, printf('%064x', i), 's' || (i * 11),
    'Which way? ' || substr(hex(zeroblob(300)), 1, 598), '[{"key":"a","text":"First way"},{"key":"b","text":"Second way"}]',
    CASE WHEN i % 6 = 0 THEN 'withdrawn' ELSE 'answered' END, at, CASE WHEN i % 6 THEN 'a' END,
    CASE WHEN i % 6 THEN substr(hex(zeroblob(100)), 1, 177) END, CASE WHEN i % 6 THEN at END, CASE WHEN i % 6 THEN at END,
    CASE WHEN i % 9 = 0 THEN at END, CASE WHEN i % 9 = 0 THEN substr(hex(zeroblob(400)), 1, 684) END,
    'a', substr(hex(zeroblob(70)), 1, 136)
  FROM clock WHERE rows = 358;

INSERT INTO owner_prs(repo, number, url, title, draft, ready)
  SELECT 'acme/app', i + 98, 'https://github.com/acme/app/pull/' || (i + 98), substr(hex(zeroblob(40)), 1, 63), 0, i % 2
  FROM clock WHERE rows = 60;
INSERT INTO wakes(key, thread, rule, event, created_at, session_id, started_at)
  SELECT 'checks-failed:' || i, 't' || (1 + i % 128),
    CASE i % 3 WHEN 0 THEN 'checks-failed' WHEN 1 THEN 'review-commented' ELSE 'question-answered' END,
    substr(hex(zeroblob(210)), 1, 404), at, 's' || (i * 4), at FROM clock WHERE rows = 881;
INSERT INTO source_events(id, source, source_key, generation, text, mode, state, policy_version, created_at)
  SELECT 'e' || i, 'github', 'acme/app#' || i, 'g', substr(hex(zeroblob(400)), 1, 761), 'auto', 'done', 1, at
  FROM clock WHERE rows = 278;
INSERT INTO asks(id, from_agent, to_agent, chain, stack, request, session_id, status, created_at, deadline_at, answer, answered_at)
  SELECT 'a' || i, 'alpha', 'beta', 'c' || i, '["alpha"]', substr(hex(zeroblob(250)), 1, 469), 's' || (i * 12),
    CASE WHEN i % 9 = 0 THEN 'expired' ELSE 'answered' END, at, at,
    CASE WHEN i % 9 THEN substr(hex(zeroblob(400)), 1, 795) END, CASE WHEN i % 9 THEN at END FROM clock WHERE rows = 335;
INSERT INTO slack_posts(channel, ts, kind, item, thread, generation, posted_at, closed_at)
  SELECT 'C1', printf('%d.%06d', ms / 1000, i), 'event', 'o' || i, 't' || (1 + i % 128), 'g', at, at FROM clock WHERE rows = 1778;
INSERT INTO slack_notification_routes(kind, item, generation, channel, subject, created_at)
  SELECT 'event', 'o' || i, 'g', 'C1', 't' || (1 + i % 128), at FROM clock WHERE rows = 1620;
INSERT INTO memory(id, scope, owner, text, created_at)
  SELECT 'm' || i, 'project', 'p1', substr(hex(zeroblob(100)), 1, 199), at FROM clock WHERE rows = 494;

INSERT INTO ci_incidents(id, thread, pr, failed_head, failed_at)
  SELECT i, 't' || (i + 50), i + 50, printf('%040x', i), at FROM clock WHERE rows = 69;
INSERT INTO ci_steps(incident, kind, head, at)
  SELECT 1 + i % 69, CASE i % 3 WHEN 0 THEN 'running' WHEN 1 THEN 'passed' ELSE 'commit' END, printf('%040x', i), at
  FROM clock WHERE rows = 372;
INSERT INTO journal(at, kind, thread, subject, text)
  SELECT at, CASE i % 6 WHEN 0 THEN 'wake' WHEN 1 THEN 'tick' WHEN 2 THEN 'ci' ELSE 'session' END, 't' || (1 + i % 129),
    's' || (1 + i % 4017), 'claude session ended: ok' FROM clock WHERE rows = 8743;
INSERT INTO health_buckets(hour, key, calls, ok, failed, timeouts, cancelled, duration_us, max_us)
  SELECT CAST(strftime('%s', 'now') / 3600 AS INTEGER) - i % 620, 'command.k' || (i / 620), 40, 40, 0, 0, 0, 400000, 20000
  FROM n WHERE i <= 15041;
INSERT INTO owner_events(id, kind, subject, body, thread, outcome, created_at, closed_at)
  SELECT 'o' || i, CASE i % 5 WHEN 0 THEN 'ready' WHEN 1 THEN 'feedback' WHEN 2 THEN 'red' WHEN 3 THEN 'report' ELSE 'approved' END,
    'https://github.com/acme/app/pull/' || i, CASE i % 5
      WHEN 3 THEN json_object('agent', 'alpha', 'trigger', 'cron', 'text', substr(hex(zeroblob(420)), 1, 826))
      ELSE json_patch(
        json_object('repo', 'acme/app', 'number', i, 'title', substr(hex(zeroblob(40)), 1, 60),
          'url', 'https://github.com/acme/app/pull/' || i, 'branch', 'feat/topic-' || i, 'head', printf('%040x', i)),
        CASE i % 5
          WHEN 1 THEN json_object('items', json_array(json_object('kind', 'comment', 'author', 'reviewer', 'text', substr(hex(zeroblob(480)), 1, 940))),
            'more', 0, 'wakes', json_array())
          WHEN 2 THEN json_object('checks', json_array('test'))
          WHEN 4 THEN json_object('reviewer', 'reviewer', 'review_url', 'https://github.com/acme/app/pull/' || i || '#review')
          ELSE '{}' END)
      END, 't' || (1 + i % 128),
    CASE WHEN i <= 1965 THEN 'closed' END, at, CASE WHEN i <= 1965 THEN at END FROM clock WHERE rows = 2025;
INSERT INTO work_results(thread, source, reference, revision, label, completed, observed)
  SELECT 't' || (1 + i % 128), CASE WHEN i % 4 THEN 'ci' ELSE 'check' END, 'run-' || i, printf('%040x', i), 'tests passed', ms, ms
  FROM clock WHERE rows = 7544;
INSERT INTO work_activity(thread, session, phase, next_step, observed)
  SELECT 't' || (i + 79), 's' || i, 'code', 'Open the PR', ms FROM clock WHERE rows = 50;
INSERT INTO followups(id, created_by, thread, text, due_at, created_at, closed_at, outcome)
  SELECT 'f' || i, 'owner', 't' || (i + 79), substr(hex(zeroblob(300)), 1, 531), at, at, at, 'done' FROM clock WHERE rows = 50;
DROP TABLE clock;
DROP TABLE n;
COMMIT;
