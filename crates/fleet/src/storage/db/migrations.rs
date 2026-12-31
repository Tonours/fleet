//! The migration list and the procedure that applies it.
use super::*;

/// The migrations, 1 to 23 verbatim from `src/storage/db.ts`; migration `n` takes the
/// database from `user_version` `n - 1` to `n`.
pub const MIGRATIONS: [&str; 109] = [
    r##"CREATE TABLE daemon_runs (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		pid INTEGER NOT NULL,
		started_at TEXT NOT NULL,
		ended_at TEXT,
		clean INTEGER NOT NULL DEFAULT 0,
		reason TEXT
	)"##,
    r##"CREATE TABLE sessions (
		id TEXT PRIMARY KEY,
		run_id INTEGER NOT NULL REFERENCES daemon_runs(id),
		kind TEXT NOT NULL CHECK (kind = 'one-shot'),
		harness TEXT NOT NULL,
		pid INTEGER,
		pid_started_at_ms REAL,
		started_at TEXT NOT NULL,
		ended_at TEXT,
		outcome TEXT,
		exit_code INTEGER,
		input_tokens INTEGER,
		cached_input_tokens INTEGER,
		output_tokens INTEGER
	);
	CREATE TABLE fleet_state (
		id INTEGER PRIMARY KEY CHECK (id = 1),
		paused INTEGER NOT NULL DEFAULT 0,
		changed_at TEXT NOT NULL
	);
	INSERT INTO fleet_state (id, paused, changed_at)
		VALUES (1, 0, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));"##,
    r##"CREATE TABLE sessions_v3 (
		id TEXT PRIMARY KEY,
		run_id INTEGER NOT NULL REFERENCES daemon_runs(id),
		kind TEXT NOT NULL CHECK (kind IN ('one-shot', 'pane')),
		harness TEXT NOT NULL,
		agent_name TEXT,
		cwd TEXT,
		workspace_id TEXT,
		pane_id TEXT,
		pid INTEGER,
		pid_started_at_ms REAL,
		started_at TEXT NOT NULL,
		ended_at TEXT,
		outcome TEXT,
		exit_code INTEGER,
		input_tokens INTEGER,
		cached_input_tokens INTEGER,
		output_tokens INTEGER
	);
	INSERT INTO sessions_v3 (id, run_id, kind, harness, pid, pid_started_at_ms,
		started_at, ended_at, outcome, exit_code, input_tokens,
		cached_input_tokens, output_tokens)
		SELECT id, run_id, kind, harness, pid, pid_started_at_ms, started_at,
			ended_at, outcome, exit_code, input_tokens, cached_input_tokens,
			output_tokens
		FROM sessions;
	DROP TABLE sessions;
	ALTER TABLE sessions_v3 RENAME TO sessions;"##,
    r##"ALTER TABLE sessions ADD COLUMN agent TEXT;
	ALTER TABLE sessions ADD COLUMN chain TEXT;
	ALTER TABLE sessions ADD COLUMN stack TEXT;
	CREATE TABLE asks (
		id TEXT PRIMARY KEY,
		from_agent TEXT NOT NULL,
		to_agent TEXT NOT NULL,
		chain TEXT NOT NULL,
		stack TEXT NOT NULL,
		request TEXT NOT NULL,
		session_id TEXT NOT NULL REFERENCES sessions(id),
		status TEXT NOT NULL CHECK (status IN ('open', 'answered', 'expired')),
		created_at TEXT NOT NULL,
		deadline_at TEXT NOT NULL,
		answer TEXT,
		answered_at TEXT,
		answer_session_id TEXT REFERENCES sessions(id)
	);
	CREATE INDEX asks_from ON asks (from_agent, created_at);
	CREATE INDEX asks_status ON asks (status, created_at);
	CREATE TABLE questions (
		id TEXT PRIMARY KEY,
		from_agent TEXT NOT NULL,
		project TEXT,
		chain TEXT NOT NULL,
		digest TEXT NOT NULL,
		session_id TEXT NOT NULL REFERENCES sessions(id),
		text TEXT NOT NULL,
		options TEXT NOT NULL,
		status TEXT NOT NULL CHECK (status IN ('open', 'answered', 'withdrawn')),
		created_at TEXT NOT NULL,
		answer_key TEXT,
		answer_text TEXT,
		answered_at TEXT,
		UNIQUE (from_agent, chain, digest)
	);
	CREATE INDEX questions_from ON questions (from_agent, created_at);
	CREATE INDEX questions_status ON questions (status, created_at);"##,
    r##"CREATE TABLE proposals (
		id TEXT PRIMARY KEY,
		agent TEXT NOT NULL,
		project TEXT,
		chain TEXT NOT NULL,
		digest TEXT NOT NULL,
		session_id TEXT NOT NULL REFERENCES sessions(id),
		tool TEXT NOT NULL,
		args TEXT NOT NULL,
		summary TEXT NOT NULL,
		preconditions TEXT NOT NULL,
		status TEXT NOT NULL CHECK (status IN ('pending', 'rejected', 'expired', 'approved', 'executing', 'done', 'failed', 'unknown')),
		created_at TEXT NOT NULL,
		expires_at TEXT NOT NULL,
		decided_at TEXT,
		decided_via TEXT,
		reject_reason TEXT CHECK (reject_reason IN ('wrong', 'unneeded', 'style', 'other')),
		note TEXT,
		settled_at TEXT,
		attempts INTEGER NOT NULL DEFAULT 0,
		external_ref TEXT,
		UNIQUE (agent, chain, digest)
	);
	CREATE INDEX proposals_status ON proposals (status, created_at);
	CREATE INDEX proposals_agent ON proposals (agent, created_at);
	CREATE TABLE memory (
		id TEXT PRIMARY KEY,
		scope TEXT NOT NULL CHECK (scope IN ('agent', 'project')),
		owner TEXT NOT NULL,
		text TEXT NOT NULL,
		created_at TEXT NOT NULL
	);
	CREATE INDEX memory_owner ON memory (scope, owner, created_at);"##,
    r##"CREATE TABLE ticks (
		id TEXT PRIMARY KEY,
		agent TEXT NOT NULL,
		trigger TEXT NOT NULL,
		slot TEXT NOT NULL,
		admitted_at TEXT NOT NULL,
		outcome TEXT CHECK (outcome IN ('ok', 'error', 'timeout', 'spawn-failed', 'output-too-large')),
		session_id TEXT REFERENCES sessions(id),
		ended_at TEXT
	);
	CREATE INDEX ticks_agent ON ticks (agent, admitted_at);
	CREATE INDEX ticks_open ON ticks (admitted_at) WHERE outcome IS NULL;
	CREATE TABLE schedule_cursors (
		agent TEXT NOT NULL,
		trigger TEXT NOT NULL,
		checked_at TEXT NOT NULL,
		PRIMARY KEY (agent, trigger)
	);"##,
    r##"ALTER TABLE proposals ADD COLUMN failure TEXT"##,
    r##"CREATE TABLE questions_v8 (
		id TEXT PRIMARY KEY,
		from_agent TEXT NOT NULL,
		project TEXT,
		chain TEXT NOT NULL,
		digest TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		text TEXT NOT NULL,
		options TEXT NOT NULL,
		status TEXT NOT NULL CHECK (status IN ('open', 'answered', 'withdrawn')),
		created_at TEXT NOT NULL,
		answer_key TEXT,
		answer_text TEXT,
		answered_at TEXT,
		UNIQUE (from_agent, chain, digest)
	);
	INSERT INTO questions_v8 (id, from_agent, project, chain, digest, session_id,
		text, options, status, created_at, answer_key, answer_text, answered_at)
		SELECT id, from_agent, project, chain, digest, session_id, text, options,
			status, created_at, answer_key, answer_text, answered_at
		FROM questions;
	DROP TABLE questions;
	ALTER TABLE questions_v8 RENAME TO questions;
	CREATE INDEX questions_from ON questions (from_agent, created_at);
	CREATE INDEX questions_status ON questions (status, created_at);"##,
    r##"CREATE TABLE interruptions (
		key TEXT PRIMARY KEY,
		at TEXT NOT NULL
	)"##,
    r##"ALTER TABLE fleet_state ADD COLUMN seen_at TEXT;
	CREATE TABLE briefs (
		id TEXT PRIMARY KEY,
		since TEXT NOT NULL,
		until TEXT NOT NULL,
		created_at TEXT NOT NULL,
		changes TEXT NOT NULL,
		synthesis TEXT,
		synthesis_status TEXT NOT NULL CHECK (synthesis_status IN ('pending', 'retry', 'done', 'failed')),
		note TEXT
	);
	CREATE INDEX briefs_created ON briefs (created_at);"##,
    r##"ALTER TABLE sessions ADD COLUMN thread TEXT;
	CREATE TABLE threads (
		id TEXT PRIMARY KEY,
		project TEXT NOT NULL,
		slug TEXT NOT NULL,
		repo TEXT,
		branch TEXT,
		base TEXT,
		dir TEXT NOT NULL,
		task TEXT NOT NULL,
		state TEXT NOT NULL CHECK (state IN ('starting', 'working', 'blocked', 'sleeping', 'resolved', 'failed')),
		error TEXT,
		session_id TEXT REFERENCES sessions(id),
		created_by TEXT NOT NULL,
		prepared_at TEXT,
		created_at TEXT NOT NULL,
		updated_at TEXT NOT NULL
	);
	CREATE INDEX threads_state ON threads (state, created_at);
	CREATE INDEX sessions_thread ON sessions (thread);"##,
    r##"CREATE TABLE questions_v12 (
		id TEXT PRIMARY KEY,
		from_agent TEXT,
		from_thread TEXT,
		project TEXT,
		chain TEXT NOT NULL,
		digest TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		text TEXT NOT NULL,
		options TEXT NOT NULL,
		status TEXT NOT NULL CHECK (status IN ('open', 'answered', 'withdrawn')),
		created_at TEXT NOT NULL,
		answer_key TEXT,
		answer_text TEXT,
		answered_at TEXT,
		delivered_at TEXT,
		CHECK ((from_agent IS NULL) = (from_thread IS NOT NULL)),
		UNIQUE (from_agent, chain, digest),
		UNIQUE (from_thread, chain, digest)
	);
	INSERT INTO questions_v12 (id, from_agent, project, chain, digest, session_id,
		text, options, status, created_at, answer_key, answer_text, answered_at)
		SELECT id, from_agent, project, chain, digest, session_id, text, options,
			status, created_at, answer_key, answer_text, answered_at
		FROM questions;
	DROP TABLE questions;
	ALTER TABLE questions_v12 RENAME TO questions;
	CREATE INDEX questions_from ON questions (from_agent, created_at);
	CREATE INDEX questions_thread ON questions (from_thread, created_at);
	CREATE INDEX questions_status ON questions (status, created_at);"##,
    r##"ALTER TABLE threads ADD COLUMN pr_number INTEGER;
	ALTER TABLE threads ADD COLUMN pr_url TEXT;
	ALTER TABLE threads ADD COLUMN pr_state TEXT CHECK (pr_state IN ('OPEN', 'CLOSED', 'MERGED'));
	ALTER TABLE threads ADD COLUMN pr_waiting TEXT;"##,
    r##"ALTER TABLE threads ADD COLUMN slept_at TEXT;
	UPDATE threads SET slept_at = updated_at WHERE state = 'sleeping';
	CREATE TABLE wakes (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		key TEXT NOT NULL UNIQUE,
		thread TEXT NOT NULL REFERENCES threads(id),
		rule TEXT NOT NULL CHECK (rule IN ('checks-failed', 'review-commented', 'question-answered')),
		event TEXT NOT NULL,
		question_id TEXT REFERENCES questions(id),
		created_at TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		started_at TEXT
	);
	CREATE INDEX wakes_pending ON wakes (thread) WHERE started_at IS NULL;"##,
    r##"CREATE TABLE wakes_v15 (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		key TEXT NOT NULL UNIQUE,
		thread TEXT NOT NULL REFERENCES threads(id),
		rule TEXT NOT NULL CHECK (rule IN ('checks-failed', 'review-commented', 'question-answered', 'resumed')),
		event TEXT NOT NULL,
		question_id TEXT REFERENCES questions(id),
		created_at TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		started_at TEXT
	);
	INSERT INTO wakes_v15 (id, key, thread, rule, event, question_id, created_at, session_id, started_at)
		SELECT id, key, thread, rule, event, question_id, created_at, session_id, started_at FROM wakes;
	DROP TABLE wakes;
	ALTER TABLE wakes_v15 RENAME TO wakes;
	CREATE INDEX wakes_pending ON wakes (thread) WHERE started_at IS NULL;"##,
    r##"CREATE TABLE wakes_v16 (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		key TEXT NOT NULL UNIQUE,
		thread TEXT NOT NULL REFERENCES threads(id),
		rule TEXT NOT NULL CHECK (rule IN ('checks-failed', 'review-commented', 'question-answered', 'resumed', 'rotated')),
		event TEXT NOT NULL,
		question_id TEXT REFERENCES questions(id),
		created_at TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		started_at TEXT
	);
	INSERT INTO wakes_v16 (id, key, thread, rule, event, question_id, created_at, session_id, started_at)
		SELECT id, key, thread, rule, event, question_id, created_at, session_id, started_at FROM wakes;
	DROP TABLE wakes;
	ALTER TABLE wakes_v16 RENAME TO wakes;
	CREATE INDEX wakes_pending ON wakes (thread) WHERE started_at IS NULL;"##,
    r##"ALTER TABLE threads ADD COLUMN resolution TEXT CHECK (resolution IN ('merged', 'closed', 'owner'));
	ALTER TABLE threads ADD COLUMN resolved_at TEXT;
	ALTER TABLE threads ADD COLUMN resolved_head TEXT;
	ALTER TABLE threads ADD COLUMN kept TEXT;"##,
    r##"ALTER TABLE threads ADD COLUMN kind TEXT NOT NULL DEFAULT 'thread' CHECK (kind IN ('thread', 'discussion'));"##,
    r##"ALTER TABLE wakes ADD COLUMN cause TEXT;
	CREATE INDEX wakes_rule ON wakes (thread, rule, created_at);
	ALTER TABLE threads ADD COLUMN checks_passed_at TEXT;"##,
    r##"ALTER TABLE threads ADD COLUMN parent TEXT;
	ALTER TABLE threads ADD COLUMN model TEXT;
	ALTER TABLE threads ADD COLUMN effort TEXT;
	ALTER TABLE threads ADD COLUMN pr_ready TEXT;"##,
    r##"ALTER TABLE threads ADD COLUMN reported TEXT;
	CREATE TABLE wakes_v21 (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		key TEXT NOT NULL UNIQUE,
		thread TEXT NOT NULL REFERENCES threads(id),
		rule TEXT NOT NULL CHECK (rule IN ('checks-failed', 'review-commented', 'question-answered', 'resumed', 'rotated', 'worker')),
		event TEXT NOT NULL,
		question_id TEXT REFERENCES questions(id),
		created_at TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		started_at TEXT,
		cause TEXT
	);
	INSERT INTO wakes_v21 (id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause)
		SELECT id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause FROM wakes;
	DROP TABLE wakes;
	ALTER TABLE wakes_v21 RENAME TO wakes;
	CREATE INDEX wakes_pending ON wakes (thread) WHERE started_at IS NULL;
	CREATE INDEX wakes_rule ON wakes (thread, rule, created_at);"##,
    r##"CREATE TABLE threads_v22 (
		id TEXT PRIMARY KEY,
		project TEXT NOT NULL,
		slug TEXT NOT NULL,
		repo TEXT,
		branch TEXT,
		base TEXT,
		dir TEXT NOT NULL,
		task TEXT NOT NULL,
		state TEXT NOT NULL CHECK (state IN ('starting', 'working', 'blocked', 'sleeping', 'resolved', 'failed')),
		error TEXT,
		session_id TEXT REFERENCES sessions(id),
		created_by TEXT NOT NULL,
		prepared_at TEXT,
		created_at TEXT NOT NULL,
		updated_at TEXT NOT NULL,
		pr_number INTEGER,
		pr_url TEXT,
		pr_state TEXT CHECK (pr_state IN ('OPEN', 'CLOSED', 'MERGED')),
		pr_waiting TEXT,
		slept_at TEXT,
		resolution TEXT CHECK (resolution IN ('merged', 'closed', 'owner', 'done')),
		resolved_at TEXT,
		resolved_head TEXT,
		kept TEXT,
		kind TEXT NOT NULL DEFAULT 'thread' CHECK (kind IN ('thread', 'discussion')),
		checks_passed_at TEXT,
		parent TEXT,
		model TEXT,
		effort TEXT,
		pr_ready TEXT,
		reported TEXT,
		done_at TEXT
	);
	INSERT INTO threads_v22 (id, project, slug, repo, branch, base, dir, task, state, error, session_id, created_by, prepared_at, created_at, updated_at, pr_number, pr_url, pr_state, pr_waiting, slept_at, resolution, resolved_at, resolved_head, kept, kind, checks_passed_at, parent, model, effort, pr_ready, reported)
		SELECT id, project, slug, repo, branch, base, dir, task, state, error, session_id, created_by, prepared_at, created_at, updated_at, pr_number, pr_url, pr_state, pr_waiting, slept_at, resolution, resolved_at, resolved_head, kept, kind, checks_passed_at, parent, model, effort, pr_ready, reported FROM threads;
	DROP TABLE threads;
	ALTER TABLE threads_v22 RENAME TO threads;
	CREATE INDEX threads_state ON threads (state, created_at);
	CREATE TABLE wakes_v22 (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		key TEXT NOT NULL UNIQUE,
		thread TEXT NOT NULL REFERENCES threads(id),
		rule TEXT NOT NULL CHECK (rule IN ('checks-failed', 'review-commented', 'question-answered', 'resumed', 'rotated', 'worker', 'asked')),
		event TEXT NOT NULL,
		question_id TEXT REFERENCES questions(id),
		created_at TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		started_at TEXT,
		cause TEXT
	);
	INSERT INTO wakes_v22 (id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause)
		SELECT id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause FROM wakes;
	DROP TABLE wakes;
	ALTER TABLE wakes_v22 RENAME TO wakes;
	CREATE INDEX wakes_pending ON wakes (thread) WHERE started_at IS NULL;
	CREATE INDEX wakes_rule ON wakes (thread, rule, created_at);
	ALTER TABLE asks ADD COLUMN typed_at TEXT;"##,
    r##"CREATE TABLE reviews (
		id TEXT PRIMARY KEY,
		repo TEXT NOT NULL,
		number INTEGER NOT NULL,
		head TEXT NOT NULL,
		url TEXT NOT NULL,
		title TEXT NOT NULL,
		author TEXT,
		state TEXT NOT NULL CHECK (state IN ('waiting', 'running', 'reviewed', 'failed', 'skipped')),
		note TEXT,
		attempts INTEGER NOT NULL DEFAULT 0,
		session_id TEXT REFERENCES sessions(id),
		report TEXT,
		verdict TEXT CHECK (verdict IN ('approve', 'comment', 'request-changes')),
		seen_at TEXT NOT NULL,
		started_at TEXT,
		ended_at TEXT
	);
	CREATE INDEX reviews_state ON reviews (state, seen_at);"##,
    r##"ALTER TABLE sessions ADD COLUMN args TEXT;"##,
    r##"ALTER TABLE questions ADD COLUMN coordinator INTEGER NOT NULL DEFAULT 0;"##,
    r##"ALTER TABLE sessions ADD COLUMN handoff_asked_at TEXT;
	ALTER TABLE sessions ADD COLUMN handoff_tokens INTEGER;"##,
    r##"ALTER TABLE threads ADD COLUMN harness TEXT CHECK (harness IN ('pi', 'claude', 'codex'));
	ALTER TABLE threads ADD COLUMN step TEXT;
	ALTER TABLE threads ADD COLUMN handover_from TEXT;
	CREATE TABLE wakes_v27 (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		key TEXT NOT NULL UNIQUE,
		thread TEXT NOT NULL REFERENCES threads(id),
		rule TEXT NOT NULL CHECK (rule IN ('checks-failed', 'review-commented', 'question-answered', 'resumed', 'rotated', 'worker', 'asked', 'handover')),
		event TEXT NOT NULL,
		question_id TEXT REFERENCES questions(id),
		created_at TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		started_at TEXT,
		cause TEXT
	);
	INSERT INTO wakes_v27 (id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause)
		SELECT id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause FROM wakes;
	DROP TABLE wakes;
	ALTER TABLE wakes_v27 RENAME TO wakes;
	CREATE INDEX wakes_pending ON wakes (thread) WHERE started_at IS NULL;
	CREATE INDEX wakes_rule ON wakes (thread, rule, created_at);"##,
    r##"CREATE TABLE tickets (
	id TEXT PRIMARY KEY,
	identifier TEXT NOT NULL,
	team TEXT NOT NULL,
	team_id TEXT NOT NULL,
	project TEXT NOT NULL,
	title TEXT NOT NULL,
	url TEXT NOT NULL,
	state TEXT NOT NULL CHECK (state IN ('waiting', 'triaging', 'shadowed', 'asking', 'trust', 'queued', 'starting', 'started', 'stopping', 'stopped', 'done', 'skipped', 'failed')),
	seen_updated_at TEXT NOT NULL,
	content_updated_at TEXT,
	hash TEXT,
	revision INTEGER NOT NULL DEFAULT 0,
	snapshot TEXT,
	triage TEXT,
	attempts INTEGER NOT NULL DEFAULT 0,
	question TEXT,
	clarification TEXT,
	thread TEXT,
	starting_at TEXT,
	move_tried_at TEXT,
	moved INTEGER NOT NULL DEFAULT 0,
	starts INTEGER NOT NULL DEFAULT 0,
	note TEXT,
	created_at TEXT NOT NULL,
	updated_at TEXT NOT NULL
);
CREATE INDEX tickets_state ON tickets (state, created_at);"##,
    r##"CREATE TABLE wakes_v29 (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		key TEXT NOT NULL UNIQUE,
		thread TEXT NOT NULL REFERENCES threads(id),
		rule TEXT NOT NULL CHECK (rule IN ('checks-failed', 'review-commented', 'question-answered', 'resumed', 'rotated', 'worker', 'asked', 'handover', 'checks-passed')),
		event TEXT NOT NULL,
		question_id TEXT REFERENCES questions(id),
		created_at TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		started_at TEXT,
		cause TEXT
	);
	INSERT INTO wakes_v29 (id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause)
		SELECT id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause FROM wakes;
	DROP TABLE wakes;
	ALTER TABLE wakes_v29 RENAME TO wakes;
	CREATE INDEX wakes_pending ON wakes (thread) WHERE started_at IS NULL;
	CREATE INDEX wakes_rule ON wakes (thread, rule, created_at);"##,
    r##"ALTER TABLE questions ADD COLUMN escalated_at TEXT;
	ALTER TABLE questions ADD COLUMN escalation TEXT;
	ALTER TABLE questions ADD COLUMN recommended TEXT;
	ALTER TABLE questions ADD COLUMN answered_by TEXT;
	ALTER TABLE questions ADD COLUMN decider_at TEXT;
	ALTER TABLE proposals ADD COLUMN decider_at TEXT;
	ALTER TABLE proposals ADD COLUMN settled_via TEXT;
	ALTER TABLE threads ADD COLUMN kept_attempts INTEGER NOT NULL DEFAULT 0;
	ALTER TABLE threads ADD COLUMN kept_retry_at TEXT;
	ALTER TABLE threads ADD COLUMN decider_at TEXT;
	UPDATE questions SET escalated_at = created_at WHERE status = 'open' AND coordinator = 0;"##,
    r##"ALTER TABLE questions ADD COLUMN opened INTEGER NOT NULL DEFAULT 0;
	CREATE TABLE slack_posts (
		channel TEXT NOT NULL,
		ts TEXT NOT NULL,
		kind TEXT NOT NULL CHECK (kind IN ('question', 'proposal', 'unknown', 'ready')),
		item TEXT NOT NULL,
		thread TEXT,
		generation TEXT NOT NULL,
		rev INTEGER NOT NULL DEFAULT 0,
		rendered_rev INTEGER NOT NULL DEFAULT 0,
		unsure_at TEXT,
		mode TEXT NOT NULL DEFAULT 'buttons' CHECK (mode IN ('buttons', 'confirm', 'reasons')),
		posted_at TEXT NOT NULL,
		closed_at TEXT,
		PRIMARY KEY (channel, ts),
		UNIQUE (kind, item, generation)
	);
	CREATE INDEX slack_posts_to_check ON slack_posts (posted_at, ts) WHERE closed_at IS NULL OR rendered_rev < rev OR unsure_at IS NOT NULL;
	CREATE TABLE slack_inbox (
		channel TEXT NOT NULL,
		ts TEXT NOT NULL,
		thread_ts TEXT,
		kind TEXT NOT NULL CHECK (kind IN ('answer', 'topo', 'chief', 'untracked')),
		target TEXT,
		text TEXT NOT NULL,
		state TEXT NOT NULL DEFAULT 'queued' CHECK (state IN ('queued', 'running', 'done', 'interrupted')),
		created_at TEXT NOT NULL,
		PRIMARY KEY (channel, ts)
	);
	CREATE INDEX slack_inbox_state ON slack_inbox (state, ts);"##,
    r##"CREATE TABLE watched_repos (
		repo TEXT PRIMARY KEY,
		since TEXT NOT NULL
	);
	CREATE TABLE owner_prs (
		repo TEXT NOT NULL,
		number INTEGER NOT NULL,
		url TEXT NOT NULL,
		title TEXT NOT NULL,
		draft INTEGER NOT NULL,
		ready INTEGER NOT NULL DEFAULT 0,
		red TEXT,
		seen TEXT NOT NULL DEFAULT '[]',
		PRIMARY KEY (repo, number)
	);
	CREATE TABLE owner_events (
		id TEXT PRIMARY KEY,
		kind TEXT NOT NULL CHECK (kind IN ('ready', 'feedback', 'red', 'ended', 'pane', 'thread', 'ticket')),
		subject TEXT NOT NULL,
		body TEXT NOT NULL,
		thread TEXT,
		outcome TEXT,
		acted_at TEXT,
		created_at TEXT NOT NULL,
		closed_at TEXT
	);
	CREATE UNIQUE INDEX owner_events_one_open ON owner_events (kind, subject) WHERE closed_at IS NULL AND kind IN ('ready', 'pane', 'thread', 'ticket');
	CREATE INDEX owner_events_open ON owner_events (subject) WHERE closed_at IS NULL;
	CREATE INDEX owner_events_created ON owner_events (created_at);
	CREATE TABLE slack_posts_v32 (
		channel TEXT NOT NULL,
		ts TEXT NOT NULL,
		kind TEXT NOT NULL CHECK (kind IN ('question', 'proposal', 'unknown', 'ready', 'event')),
		item TEXT NOT NULL,
		thread TEXT,
		generation TEXT NOT NULL,
		rev INTEGER NOT NULL DEFAULT 0,
		rendered_rev INTEGER NOT NULL DEFAULT 0,
		unsure_at TEXT,
		mode TEXT NOT NULL DEFAULT 'buttons' CHECK (mode IN ('buttons', 'confirm', 'reasons')),
		posted_at TEXT NOT NULL,
		closed_at TEXT,
		PRIMARY KEY (channel, ts),
		UNIQUE (kind, item, generation)
	);
	INSERT INTO slack_posts_v32 (channel, ts, kind, item, thread, generation, rev, rendered_rev, unsure_at, mode, posted_at, closed_at)
		SELECT channel, ts, kind, item, thread, generation, rev, rendered_rev, unsure_at, mode, posted_at, closed_at FROM slack_posts;
	DROP TABLE slack_posts;
	ALTER TABLE slack_posts_v32 RENAME TO slack_posts;
	CREATE INDEX slack_posts_to_check ON slack_posts (posted_at, ts) WHERE closed_at IS NULL OR rendered_rev < rev OR unsure_at IS NOT NULL;"##,
    r##"CREATE TABLE slack_posts_v33 (
		channel TEXT NOT NULL,
		ts TEXT NOT NULL,
		kind TEXT NOT NULL CHECK (kind IN ('question', 'proposal', 'unknown', 'ready', 'event', 'progress')),
		item TEXT NOT NULL,
		thread TEXT,
		generation TEXT NOT NULL,
		rev INTEGER NOT NULL DEFAULT 0,
		rendered_rev INTEGER NOT NULL DEFAULT 0,
		unsure_at TEXT,
		mode TEXT NOT NULL DEFAULT 'buttons' CHECK (mode IN ('buttons', 'confirm', 'reasons')),
		posted_at TEXT NOT NULL,
		closed_at TEXT,
		PRIMARY KEY (channel, ts),
		UNIQUE (kind, item, generation)
	);
	INSERT INTO slack_posts_v33 (channel, ts, kind, item, thread, generation, rev, rendered_rev, unsure_at, mode, posted_at, closed_at)
		SELECT channel, ts, kind, item, thread, generation, rev, rendered_rev, unsure_at, mode, posted_at, closed_at FROM slack_posts;
	DROP TABLE slack_posts;
	ALTER TABLE slack_posts_v33 RENAME TO slack_posts;
	CREATE INDEX slack_posts_to_check ON slack_posts (posted_at, ts) WHERE closed_at IS NULL OR rendered_rev < rev OR unsure_at IS NOT NULL;
	CREATE TABLE slack_inbox_v33 (
		channel TEXT NOT NULL,
		ts TEXT NOT NULL,
		thread_ts TEXT,
		kind TEXT NOT NULL CHECK (kind IN ('answer', 'topo', 'chief', 'untracked', 'command')),
		target TEXT,
		text TEXT NOT NULL,
		state TEXT NOT NULL DEFAULT 'queued' CHECK (state IN ('queued', 'running', 'done', 'interrupted')),
		created_at TEXT NOT NULL,
		PRIMARY KEY (channel, ts)
	);
	INSERT INTO slack_inbox_v33 (channel, ts, thread_ts, kind, target, text, state, created_at)
		SELECT channel, ts, thread_ts, kind, target, text, state, created_at FROM slack_inbox;
	DROP TABLE slack_inbox;
	ALTER TABLE slack_inbox_v33 RENAME TO slack_inbox;
	CREATE INDEX slack_inbox_state ON slack_inbox (state, ts);
	CREATE TABLE owner_events_v33 (
		id TEXT PRIMARY KEY,
		kind TEXT NOT NULL CHECK (kind IN ('ready', 'feedback', 'red', 'ended', 'pane', 'thread', 'ticket', 'budget', 'report')),
		subject TEXT NOT NULL,
		body TEXT NOT NULL,
		thread TEXT,
		outcome TEXT,
		acted_at TEXT,
		created_at TEXT NOT NULL,
		closed_at TEXT
	);
	INSERT INTO owner_events_v33 (id, kind, subject, body, thread, outcome, acted_at, created_at, closed_at)
		SELECT id, kind, subject, body, thread, outcome, acted_at, created_at, closed_at FROM owner_events;
	DROP TABLE owner_events;
	ALTER TABLE owner_events_v33 RENAME TO owner_events;
	CREATE UNIQUE INDEX owner_events_one_open ON owner_events (kind, subject) WHERE closed_at IS NULL AND kind IN ('ready', 'pane', 'thread', 'ticket', 'budget');
	CREATE INDEX owner_events_open ON owner_events (subject) WHERE closed_at IS NULL;
	CREATE INDEX owner_events_created ON owner_events (created_at);
	ALTER TABLE threads ADD COLUMN plan INTEGER NOT NULL DEFAULT 0;
	ALTER TABLE threads ADD COLUMN budget_from TEXT;
	CREATE TABLE slack_digest (
		kind TEXT NOT NULL,
		item TEXT NOT NULL,
		generation TEXT NOT NULL,
		line TEXT NOT NULL,
		captured_at TEXT NOT NULL,
		posted_at TEXT,
		PRIMARY KEY (kind, item, generation)
	);
	CREATE TABLE slack_sending (
		kind TEXT NOT NULL,
		item TEXT NOT NULL,
		generation TEXT NOT NULL,
		channel TEXT NOT NULL,
		started_at TEXT NOT NULL,
		PRIMARY KEY (kind, item, generation)
	);
	CREATE TABLE slack_watch (
		id INTEGER PRIMARY KEY CHECK (id = 1),
		channel TEXT NOT NULL,
		message_id TEXT NOT NULL,
		post_at TEXT NOT NULL
	);"##,
    r##"ALTER TABLE questions ADD COLUMN plan INTEGER NOT NULL DEFAULT 0;"##,
    r##"CREATE TABLE slack_inbox_v35 (
		channel TEXT NOT NULL,
		ts TEXT NOT NULL,
		thread_ts TEXT,
		kind TEXT NOT NULL CHECK (kind IN ('answer', 'topo', 'chief', 'untracked', 'command', 'mention')),
		target TEXT,
		text TEXT NOT NULL,
		state TEXT NOT NULL DEFAULT 'queued' CHECK (state IN ('queued', 'running', 'done', 'interrupted')),
		created_at TEXT NOT NULL,
		PRIMARY KEY (channel, ts)
	);
	INSERT INTO slack_inbox_v35 (channel, ts, thread_ts, kind, target, text, state, created_at)
		SELECT channel, ts, thread_ts, kind, target, text, state, created_at FROM slack_inbox;
	DROP TABLE slack_inbox;
	ALTER TABLE slack_inbox_v35 RENAME TO slack_inbox;
	CREATE INDEX slack_inbox_state ON slack_inbox (state, ts);"##,
    r##"CREATE TABLE wakes_v36 (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		key TEXT NOT NULL UNIQUE,
		thread TEXT NOT NULL REFERENCES threads(id),
		rule TEXT NOT NULL CHECK (rule IN ('checks-failed', 'review-commented', 'question-answered', 'resumed', 'rotated', 'worker', 'asked', 'handover', 'checks-passed', 'job-done', 'turn-failed')),
		event TEXT NOT NULL,
		question_id TEXT REFERENCES questions(id),
		created_at TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		started_at TEXT,
		cause TEXT
	);
	INSERT INTO wakes_v36 (id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause)
		SELECT id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause FROM wakes;
	DROP TABLE wakes;
	ALTER TABLE wakes_v36 RENAME TO wakes;
	CREATE INDEX wakes_pending ON wakes (thread) WHERE started_at IS NULL;
	CREATE INDEX wakes_rule ON wakes (thread, rule, created_at);"##,
    r##"CREATE TABLE subscriptions (
        thread TEXT NOT NULL REFERENCES threads(id),
        source TEXT NOT NULL CHECK (source IN ('slack', 'github', 'linear')),
        source_key TEXT NOT NULL,
        following INTEGER NOT NULL CHECK (following IN (0, 1)),
        PRIMARY KEY (thread, source, source_key)
    );
    CREATE INDEX subscriptions_source ON subscriptions (source, source_key);
    CREATE TABLE source_events (
        id TEXT PRIMARY KEY,
        source TEXT NOT NULL CHECK (source IN ('owner', 'slack', 'github', 'linear')),
        source_key TEXT NOT NULL,
        generation TEXT NOT NULL,
        text TEXT NOT NULL,
        mode TEXT NOT NULL CHECK (mode IN ('off', 'observe', 'auto')),
        state TEXT NOT NULL CHECK (state IN ('observed', 'queued', 'running', 'done', 'failed', 'interrupted')),
        policy_version INTEGER NOT NULL,
        created_at TEXT NOT NULL,
        decision TEXT,
        UNIQUE (source, source_key, generation)
    );
    CREATE INDEX source_events_state ON source_events (state, created_at);
    CREATE TABLE source_deliveries (
        event TEXT NOT NULL REFERENCES source_events(id),
        thread TEXT NOT NULL REFERENCES threads(id),
        ask TEXT NOT NULL,
        PRIMARY KEY (event, thread)
    );
    CREATE TABLE watchdog_reports (
        id TEXT PRIMARY KEY,
        thread TEXT NOT NULL REFERENCES threads(id),
        recovery INTEGER NOT NULL CHECK (recovery IN (0,1)),
        created_at TEXT NOT NULL
    );
    CREATE TABLE asks_v37 (
        id TEXT PRIMARY KEY,
        from_agent TEXT NOT NULL,
        to_agent TEXT NOT NULL,
        chain TEXT NOT NULL,
        stack TEXT NOT NULL,
        request TEXT NOT NULL,
        session_id TEXT REFERENCES sessions(id),
        status TEXT NOT NULL CHECK (status IN ('open', 'answered', 'expired')),
        created_at TEXT NOT NULL,
        deadline_at TEXT NOT NULL,
        answer TEXT,
        answered_at TEXT,
        answer_session_id TEXT REFERENCES sessions(id),
        typed_at TEXT
    );
    INSERT INTO asks_v37 SELECT id, from_agent, to_agent, chain, stack, request, session_id,
        status, created_at, deadline_at, answer, answered_at, answer_session_id, typed_at FROM asks;
    DROP TABLE asks;
    ALTER TABLE asks_v37 RENAME TO asks;
    CREATE INDEX asks_from ON asks (from_agent, created_at);
    CREATE INDEX asks_status ON asks (status, created_at);"##,
    r##"CREATE TABLE ahead_jobs (
        id TEXT PRIMARY KEY,
        event TEXT NOT NULL UNIQUE REFERENCES source_events(id),
        repo TEXT NOT NULL,
        source_key TEXT NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('ci','issue')),
        number INTEGER NOT NULL,
        base TEXT NOT NULL,
        base_branch TEXT NOT NULL,
        rule_hash TEXT NOT NULL,
        state TEXT NOT NULL CHECK (state IN ('observed','queued','running','confirmed','not-reproduced','failed','interrupted','cancelled','publishing','published','unknown')),
        phase TEXT NOT NULL,
        candidate TEXT,
        gitdir TEXT,
        session_id TEXT,
        url TEXT,
        note TEXT,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE INDEX ahead_jobs_state ON ahead_jobs (state, created_at);
    CREATE TABLE ahead_runs (
        id TEXT PRIMARY KEY,
        job TEXT NOT NULL REFERENCES ahead_jobs(id),
        started_at TEXT NOT NULL,
        ended_at TEXT,
        directory TEXT,
        note TEXT
    );
    CREATE INDEX ahead_runs_started ON ahead_runs (started_at);
    CREATE TABLE ahead_processes (
        lease TEXT NOT NULL,
        tag TEXT NOT NULL,
        pid INTEGER NOT NULL,
        started REAL NOT NULL,
        pgid INTEGER NOT NULL,
        PRIMARY KEY (lease, pid, started)
    );"##,
    r##"CREATE TABLE slack_reviews (
        thread TEXT PRIMARY KEY,
        channel TEXT NOT NULL,
        root_ts TEXT NOT NULL,
        request_ts TEXT NOT NULL,
        repo TEXT NOT NULL,
        number INTEGER NOT NULL,
        head TEXT NOT NULL,
        reviewer TEXT NOT NULL,
        own INTEGER NOT NULL,
        baseline_review INTEGER NOT NULL,
        created_at TEXT NOT NULL,
        verify_started_at TEXT,
        result TEXT,
        reaction TEXT NOT NULL DEFAULT 'pending' CHECK (reaction IN ('pending','done','unavailable')),
        reacted_at TEXT,
        UNIQUE (channel, request_ts)
    );
    CREATE TABLE slack_posts_v39 (
        channel TEXT NOT NULL, ts TEXT NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('question','proposal','unknown','ready','event','progress','review')),
        item TEXT NOT NULL, thread TEXT, generation TEXT NOT NULL,
        rev INTEGER NOT NULL DEFAULT 0, rendered_rev INTEGER NOT NULL DEFAULT 0,
        unsure_at TEXT,
        mode TEXT NOT NULL DEFAULT 'buttons' CHECK (mode IN ('buttons','confirm','reasons')),
        posted_at TEXT NOT NULL, closed_at TEXT,
        PRIMARY KEY (channel, ts), UNIQUE (kind, item, generation)
    );
    INSERT INTO slack_posts_v39 SELECT channel,ts,kind,item,thread,generation,rev,rendered_rev,unsure_at,mode,posted_at,closed_at FROM slack_posts;
    DROP TABLE slack_posts;
    ALTER TABLE slack_posts_v39 RENAME TO slack_posts;
    CREATE INDEX slack_posts_to_check ON slack_posts (posted_at, ts) WHERE closed_at IS NULL OR rendered_rev < rev OR unsure_at IS NOT NULL;"##,
    r##"CREATE TABLE automation_rules (
        name TEXT PRIMARY KEY,
        since TEXT NOT NULL
    );
    CREATE TABLE automation_runs (
        automation TEXT NOT NULL,
        event TEXT NOT NULL,
        subject TEXT NOT NULL,
        outcome TEXT NOT NULL CHECK (outcome IN ('shadowed', 'acted', 'failed')),
        detail TEXT,
        created_at TEXT NOT NULL,
        PRIMARY KEY (automation, event)
    );
    CREATE INDEX automation_runs_at ON automation_runs (created_at);"##,
    r##"ALTER TABLE threads ADD COLUMN profile TEXT;"##,
    r##"ALTER TABLE threads ADD COLUMN limited_until TEXT;"##,
    r##"ALTER TABLE owner_events ADD COLUMN tick TEXT;"##,
    r##"ALTER TABLE questions ADD COLUMN tick TEXT;"##,
    r##"ALTER TABLE tickets ADD COLUMN specialist TEXT;
ALTER TABLE tickets ADD COLUMN tick TEXT;"##,
    r##"CREATE TABLE memory_v46 (
		id TEXT PRIMARY KEY,
		scope TEXT NOT NULL CHECK (scope IN ('agent', 'project', 'shared')),
		owner TEXT NOT NULL,
		text TEXT NOT NULL,
		created_at TEXT NOT NULL
	);
	INSERT INTO memory_v46 (id, scope, owner, text, created_at)
		SELECT id, scope, owner, text, created_at FROM memory;
	DROP TABLE memory;
	ALTER TABLE memory_v46 RENAME TO memory;
	CREATE INDEX memory_owner ON memory (scope, owner, created_at);"##,
    r##"ALTER TABLE threads ADD COLUMN primary_profile TEXT;
ALTER TABLE threads ADD COLUMN primary_until TEXT;"##,
    r##"CREATE TABLE owner_events_v48 (
        id TEXT PRIMARY KEY,
        kind TEXT NOT NULL CHECK (kind IN ('ready', 'feedback', 'red', 'ended', 'pane', 'thread', 'ticket', 'budget', 'report', 'approved')),
        subject TEXT NOT NULL,
        body TEXT NOT NULL,
        thread TEXT,
        outcome TEXT,
        acted_at TEXT,
        created_at TEXT NOT NULL,
        closed_at TEXT,
        tick TEXT
    );
    INSERT INTO owner_events_v48 (id,kind,subject,body,thread,outcome,acted_at,created_at,closed_at,tick)
        SELECT id,kind,subject,body,thread,outcome,acted_at,created_at,closed_at,tick FROM owner_events;
    DROP TABLE owner_events;
    ALTER TABLE owner_events_v48 RENAME TO owner_events;
    CREATE UNIQUE INDEX owner_events_one_open ON owner_events (kind, subject) WHERE closed_at IS NULL AND kind IN ('ready', 'pane', 'thread', 'ticket', 'budget');
    CREATE INDEX owner_events_open ON owner_events (subject) WHERE closed_at IS NULL;
    CREATE INDEX owner_events_created ON owner_events (created_at);"##,
    r##"ALTER TABLE slack_reviews ADD COLUMN executor TEXT NOT NULL DEFAULT 'thread' CHECK (executor IN ('thread','watcher'));
    ALTER TABLE slack_reviews ADD COLUMN receipt TEXT;"##,
    r##"CREATE TABLE slack_notification_routes (
        kind TEXT NOT NULL CHECK (kind = 'event'),
        item TEXT NOT NULL,
        generation TEXT NOT NULL,
        channel TEXT NOT NULL,
        subject TEXT NOT NULL,
        root_ts TEXT,
        retired INTEGER NOT NULL DEFAULT 0 CHECK (retired IN (0,1)),
        created_at TEXT NOT NULL,
        PRIMARY KEY (kind, item, generation)
    );
    CREATE INDEX slack_notification_subject ON slack_notification_routes (channel, subject, created_at);"##,
    r##"CREATE TABLE slack_review_sources (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        thread TEXT NOT NULL REFERENCES slack_reviews(thread) ON DELETE CASCADE,
        channel TEXT NOT NULL,
        ts TEXT NOT NULL,
        eyes_done INTEGER NOT NULL DEFAULT 0 CHECK (eyes_done IN (0, 1)),
        reset_status INTEGER NOT NULL DEFAULT 0 CHECK (reset_status IN (0, 1)),
        UNIQUE (channel, ts)
    );
    CREATE INDEX slack_review_sources_thread ON slack_review_sources(thread, id);"##,
    r##"ALTER TABLE sessions ADD COLUMN ask_id TEXT;
CREATE INDEX sessions_one_shot ON sessions (kind, ended_at);"##,
    r##"ALTER TABLE threads ADD COLUMN note TEXT;
ALTER TABLE threads ADD COLUMN note_at TEXT;"##,
    r##"ALTER TABLE slack_reviews ADD COLUMN evidence_key TEXT;
ALTER TABLE slack_reviews ADD COLUMN evidence_at TEXT;"##,
    r##"CREATE TABLE relays (
        thread TEXT PRIMARY KEY,
        plan_profile TEXT NOT NULL,
        implement_profile TEXT NOT NULL,
        phase TEXT NOT NULL CHECK (phase IN ('planning','judging','amending','asking','implementing','stopped')),
        authors TEXT NOT NULL,
        print TEXT,
        attempt TEXT,
        adversary TEXT,
        adversary_family TEXT,
        verdict TEXT CHECK (verdict IN ('approve','contest','failed')),
        findings TEXT,
        question TEXT,
        message TEXT,
        contests INTEGER NOT NULL DEFAULT 0,
        returns INTEGER NOT NULL DEFAULT 0,
        runs INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );"##,
    r##"ALTER TABLE sessions ADD COLUMN profile TEXT;
ALTER TABLE sessions ADD COLUMN stage TEXT CHECK (stage IN ('plan','implement','adversary'));"##,
    r##"CREATE TABLE pr_autofix (
        repo TEXT NOT NULL,
        number INTEGER NOT NULL,
        passes INTEGER NOT NULL DEFAULT 0,
        head TEXT NOT NULL,
        state TEXT NOT NULL CHECK (state IN ('fixing','clean','exhausted')),
        findings INTEGER NOT NULL DEFAULT 0,
        detail TEXT,
        thread TEXT,
        requested_heads TEXT NOT NULL DEFAULT '[]',
        clean_head TEXT,
        updated_at TEXT NOT NULL,
        delivered INTEGER NOT NULL DEFAULT 0,
        starts INTEGER NOT NULL DEFAULT 0,
        claimed_at INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (repo, number)
    );"##,
    r##"ALTER TABLE questions ADD COLUMN recommended_text TEXT;"##,
    r##"ALTER TABLE owner_prs ADD COLUMN review TEXT NOT NULL DEFAULT 'null';
    CREATE TABLE tech_pr_scans (
        channel TEXT PRIMARY KEY,
        oldest TEXT NOT NULL,
        latest TEXT NOT NULL,
        cursor TEXT NOT NULL,
        next_at INTEGER NOT NULL
    );
    CREATE TABLE tech_pr_messages (
        channel TEXT NOT NULL,
        ts TEXT NOT NULL,
        prs TEXT NOT NULL,
        applied TEXT NOT NULL DEFAULT 'null',
        ignored INTEGER NOT NULL DEFAULT 0 CHECK(ignored IN (0,1)),
        attempted_at INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY(channel,ts)
    );"##,
    r##"CREATE TABLE health_buckets (
        hour INTEGER NOT NULL,
        key TEXT NOT NULL,
        calls INTEGER NOT NULL,
        ok INTEGER NOT NULL,
        failed INTEGER NOT NULL,
        timeouts INTEGER NOT NULL,
        cancelled INTEGER NOT NULL,
        duration_us INTEGER NOT NULL,
        max_us INTEGER NOT NULL,
        PRIMARY KEY(hour, key)
    );"##,
    r##"CREATE TABLE queued_starts (
        id TEXT PRIMARY KEY,
        queue TEXT NOT NULL,
        project TEXT NOT NULL,
        slug TEXT NOT NULL,
        params TEXT NOT NULL,
        created_by TEXT NOT NULL,
        parent TEXT,
        state TEXT NOT NULL CHECK (state IN ('queued','started','failed','cancelled')),
        thread TEXT REFERENCES threads(id),
        error TEXT,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        CHECK ((state = 'started') = (thread IS NOT NULL))
    );
    CREATE INDEX queued_starts_state ON queued_starts (state, queue, created_at);
    CREATE TABLE queue_caps (
        queue TEXT PRIMARY KEY,
        max INTEGER NOT NULL CHECK (max BETWEEN 1 AND 8),
        set_by TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );"##,
    r##"CREATE TABLE deferred_handovers (
        id TEXT PRIMARY KEY,
        thread TEXT NOT NULL REFERENCES threads(id),
        step TEXT NOT NULL,
        harness TEXT,
        profile TEXT,
        model TEXT,
        effort TEXT,
        author_kind TEXT NOT NULL CHECK (author_kind IN ('owner','chief','specialist','coordinator')),
        author_name TEXT,
        state TEXT NOT NULL CHECK (state IN ('waiting','applied','expired','cancelled')),
        waits_on TEXT NOT NULL,
        error TEXT,
        created_at TEXT NOT NULL,
        expires_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        CHECK ((author_kind IN ('specialist','coordinator')) = (author_name IS NOT NULL))
    );
    CREATE UNIQUE INDEX deferred_handovers_waiting ON deferred_handovers (thread) WHERE state = 'waiting';
    CREATE INDEX deferred_handovers_state ON deferred_handovers (state, updated_at);"##,
    r##"ALTER TABLE automation_runs RENAME TO automation_runs_v62;
    CREATE TABLE automation_runs (
        automation TEXT NOT NULL,
        event TEXT NOT NULL,
        subject TEXT NOT NULL,
        outcome TEXT NOT NULL CHECK (outcome IN ('shadowed', 'acted', 'failed', 'reserved', 'verify-needed', 'acknowledged', 'closed-unverified')),
        detail TEXT,
        created_at TEXT NOT NULL,
        action TEXT CHECK (action IN ('start','retry-thread','retry-ticket')),
        settled_at TEXT,
        PRIMARY KEY (automation, event),
        CHECK (action IS NOT NULL OR outcome IN ('shadowed','acted','failed'))
    );
    INSERT INTO automation_runs(automation,event,subject,outcome,detail,created_at)
        SELECT automation,event,subject,outcome,detail,created_at FROM automation_runs_v62 ORDER BY rowid;
    DROP TABLE automation_runs_v62;
    CREATE INDEX automation_runs_at ON automation_runs (created_at);
    CREATE UNIQUE INDEX automation_event_hold ON automation_runs (event)
        WHERE outcome IN ('reserved','verify-needed');"##,
    include_str!("ci_recovery.sql"),
    "ALTER TABLE sessions ADD COLUMN runtime TEXT;",
    r##"CREATE TABLE owner_events_v66 (
        id TEXT PRIMARY KEY,
        kind TEXT NOT NULL CHECK (kind IN ('ready', 'feedback', 'red', 'ended', 'pane', 'thread', 'ticket', 'budget', 'report', 'approved', 'conflict')),
        subject TEXT NOT NULL,
        body TEXT NOT NULL,
        thread TEXT,
        outcome TEXT,
        acted_at TEXT,
        created_at TEXT NOT NULL,
        closed_at TEXT,
        tick TEXT
    );
    INSERT INTO owner_events_v66 (id,kind,subject,body,thread,outcome,acted_at,created_at,closed_at,tick)
        SELECT id,kind,subject,body,thread,outcome,acted_at,created_at,closed_at,tick FROM owner_events;
    DROP TABLE owner_events;
    ALTER TABLE owner_events_v66 RENAME TO owner_events;
    CREATE UNIQUE INDEX owner_events_one_open ON owner_events (kind, subject) WHERE closed_at IS NULL AND kind IN ('ready', 'pane', 'thread', 'ticket', 'budget');
    CREATE INDEX owner_events_open ON owner_events (subject) WHERE closed_at IS NULL;
    CREATE INDEX owner_events_created ON owner_events (created_at);
    ALTER TABLE owner_prs ADD COLUMN conflict TEXT;"##,
    r##"CREATE TABLE journal (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        at TEXT NOT NULL,
        kind TEXT NOT NULL,
        thread TEXT,
        subject TEXT NOT NULL,
        text TEXT NOT NULL
    );
    CREATE INDEX journal_at ON journal (at);
    CREATE TABLE journal_meta (epoch TEXT NOT NULL);
    INSERT INTO journal_meta (epoch) VALUES (lower(hex(randomblob(16))));"##,
    r##"CREATE INDEX wakes_started ON wakes (started_at);
CREATE INDEX ticks_ended ON ticks (ended_at);"##,
    include_str!("thread_steps.sql"),
    "ALTER TABLE sessions ADD COLUMN mode TEXT;\nALTER TABLE sessions ADD COLUMN follow_up INTEGER NOT NULL DEFAULT 0;\nALTER TABLE sessions ADD COLUMN launch TEXT;",
    "CREATE TABLE ladder (thread TEXT PRIMARY KEY REFERENCES threads(id), since TEXT, step INTEGER NOT NULL DEFAULT 0, step_at TEXT, updated_at TEXT NOT NULL);",
    "ALTER TABLE threads ADD COLUMN done_when TEXT;\nALTER TABLE threads ADD COLUMN done_evidence TEXT;\nALTER TABLE threads ADD COLUMN resolve_reason TEXT;",
    "CREATE TABLE followups (id TEXT PRIMARY KEY, created_by TEXT NOT NULL, thread TEXT REFERENCES threads(id), text TEXT NOT NULL, due_at TEXT, on_event TEXT CHECK (on_event IN ('checks','resolved')), created_at TEXT NOT NULL, closed_at TEXT, outcome TEXT, CHECK ((due_at IS NULL) <> (on_event IS NULL)), CHECK (on_event IS NULL OR thread IS NOT NULL));",
    "CREATE TABLE fixed_notices (repo TEXT NOT NULL, number INTEGER NOT NULL, reviewer TEXT NOT NULL, event TEXT NOT NULL, url TEXT NOT NULL, branch TEXT NOT NULL, thread TEXT, pushed_at INTEGER NOT NULL, state TEXT NOT NULL CHECK (state IN ('waiting','woken','due','sent','skipped')), email TEXT, detail TEXT, updated_at TEXT NOT NULL, PRIMARY KEY (repo, number, reviewer, event));\nCREATE TABLE reviewer_slack (login TEXT PRIMARY KEY, email TEXT, slack TEXT, missing TEXT, checked_at TEXT NOT NULL);",
    r##"CREATE TABLE slack_reviews_old AS SELECT * FROM slack_reviews;
    CREATE TABLE slack_review_sources_old AS SELECT * FROM slack_review_sources;
    DROP TABLE slack_review_sources;
    DROP TABLE slack_reviews;
    CREATE TABLE slack_reviews (
        thread TEXT PRIMARY KEY,
        channel TEXT NOT NULL,
        root_ts TEXT NOT NULL,
        request_ts TEXT NOT NULL,
        repo TEXT NOT NULL,
        number INTEGER NOT NULL,
        head TEXT NOT NULL,
        reviewer TEXT NOT NULL,
        own INTEGER NOT NULL,
        baseline_review INTEGER NOT NULL,
        created_at TEXT NOT NULL,
        verify_started_at TEXT,
        result TEXT,
        reaction TEXT NOT NULL DEFAULT 'pending' CHECK (reaction IN ('pending','done','unavailable')),
        reacted_at TEXT,
        executor TEXT NOT NULL DEFAULT 'thread' CHECK (executor IN ('thread','watcher')),
        receipt TEXT,
        evidence_key TEXT,
        evidence_at TEXT,
        UNIQUE (channel, request_ts, repo, number)
    );
    CREATE TABLE slack_review_sources (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        thread TEXT NOT NULL REFERENCES slack_reviews(thread) ON DELETE CASCADE,
        channel TEXT NOT NULL,
        ts TEXT NOT NULL,
        eyes_done INTEGER NOT NULL DEFAULT 0 CHECK (eyes_done IN (0, 1)),
        reset_status INTEGER NOT NULL DEFAULT 0 CHECK (reset_status IN (0, 1)),
        UNIQUE (thread, channel, ts)
    );
    INSERT INTO slack_reviews (thread,channel,root_ts,request_ts,repo,number,head,reviewer,own,baseline_review,created_at,verify_started_at,result,reaction,reacted_at,executor,receipt,evidence_key,evidence_at)
        SELECT thread,channel,root_ts,request_ts,repo,number,head,reviewer,own,baseline_review,created_at,verify_started_at,result,reaction,reacted_at,executor,receipt,evidence_key,evidence_at FROM slack_reviews_old ORDER BY rowid;
    INSERT INTO slack_review_sources (id,thread,channel,ts,eyes_done,reset_status)
        SELECT id,thread,channel,ts,eyes_done,reset_status FROM slack_review_sources_old ORDER BY id;
    DROP TABLE slack_review_sources_old;
    DROP TABLE slack_reviews_old;
    CREATE INDEX slack_review_sources_thread ON slack_review_sources(thread, id);
    CREATE INDEX slack_review_sources_message ON slack_review_sources(channel, ts);"##,
    "ALTER TABLE wakes ADD COLUMN head TEXT;",
    "CREATE TABLE reaction_gate (id INTEGER PRIMARY KEY CHECK (id = 1), enabled_at INTEGER NOT NULL);\nCREATE TABLE reaction_triggers (channel TEXT NOT NULL, ts TEXT NOT NULL, event_ts TEXT NOT NULL, PRIMARY KEY (channel, ts, event_ts));",
    r##"CREATE TABLE review_followups (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        channel TEXT NOT NULL,
        root_ts TEXT NOT NULL,
        request_ts TEXT NOT NULL,
        repo TEXT NOT NULL,
        number INTEGER NOT NULL,
        thread TEXT NOT NULL,
        head TEXT NOT NULL,
        verified_head TEXT NOT NULL,
        verified_at INTEGER NOT NULL,
        replied_at INTEGER NOT NULL,
        last_event_at INTEGER NOT NULL,
        runs INTEGER NOT NULL DEFAULT 0,
        state TEXT NOT NULL DEFAULT 'open' CHECK (state IN ('open', 'closed')),
        reason TEXT,
        updated_at TEXT NOT NULL,
        UNIQUE (channel, root_ts, repo, number)
    );
    CREATE INDEX review_followups_open ON review_followups(state, id);"##,
    r##"CREATE TABLE owner_events_v79 (
        id TEXT PRIMARY KEY,
        kind TEXT NOT NULL CHECK (kind IN ('ready', 'feedback', 'red', 'ended', 'pane', 'thread', 'ticket', 'budget', 'report', 'approved', 'conflict', 'spend')),
        subject TEXT NOT NULL,
        body TEXT NOT NULL,
        thread TEXT,
        outcome TEXT,
        acted_at TEXT,
        created_at TEXT NOT NULL,
        closed_at TEXT,
        tick TEXT
    );
    INSERT INTO owner_events_v79 (id,kind,subject,body,thread,outcome,acted_at,created_at,closed_at,tick)
        SELECT id,kind,subject,body,thread,outcome,acted_at,created_at,closed_at,tick FROM owner_events;
    DROP TABLE owner_events;
    ALTER TABLE owner_events_v79 RENAME TO owner_events;
    CREATE UNIQUE INDEX owner_events_one_open ON owner_events (kind, subject) WHERE closed_at IS NULL AND kind IN ('ready', 'pane', 'thread', 'ticket', 'budget', 'spend');
    CREATE INDEX owner_events_open ON owner_events (subject) WHERE closed_at IS NULL;
    CREATE INDEX owner_events_created ON owner_events (created_at);"##,
    r##"ALTER TABLE questions ADD COLUMN reminded_at TEXT;"##,
    r##"ALTER TABLE tickets ADD COLUMN move_attempts INTEGER NOT NULL DEFAULT 0;
    UPDATE tickets SET move_attempts = 1 WHERE move_tried_at IS NOT NULL;"##,
    r##"ALTER TABLE queue_caps ADD COLUMN hold INTEGER NOT NULL DEFAULT 0 CHECK (hold IN (0, 1));"##,
    r##"CREATE TABLE desktop_conversations (
        id TEXT PRIMARY KEY, label TEXT NOT NULL, root TEXT, created INTEGER NOT NULL
    );
    INSERT INTO desktop_conversations VALUES ('global','Avec Fleet',NULL,0);
    CREATE TABLE desktop_aliases (
        alias TEXT PRIMARY KEY, conversation TEXT NOT NULL REFERENCES desktop_conversations(id)
    );
    CREATE TABLE desktop_turns (
        seq INTEGER PRIMARY KEY AUTOINCREMENT, operation TEXT UNIQUE NOT NULL,
        conversation TEXT NOT NULL REFERENCES desktop_conversations(id), previous INTEGER NOT NULL,
        message TEXT NOT NULL, recipient TEXT NOT NULL, sent INTEGER NOT NULL,
        state TEXT NOT NULL CHECK(state IN ('pending','answered','failed','interrupted')),
        reply TEXT, finished INTEGER, session TEXT
    );
    CREATE INDEX desktop_history ON desktop_turns(conversation,seq);
    CREATE UNIQUE INDEX desktop_busy ON desktop_turns(conversation) WHERE state='pending';
    CREATE TABLE desktop_reads (
        space TEXT PRIMARY KEY, epoch TEXT NOT NULL, seq INTEGER NOT NULL, witness TEXT
    );
    CREATE TABLE desktop_returns (
        id INTEGER PRIMARY KEY, at INTEGER NOT NULL, summary TEXT NOT NULL
    );
    CREATE TABLE desktop_policy (id INTEGER PRIMARY KEY CHECK(id=1), quiet INTEGER NOT NULL);
    INSERT INTO desktop_policy VALUES (1,0);
    CREATE TABLE desktop_watches (
        conversation TEXT PRIMARY KEY REFERENCES desktop_conversations(id), thread TEXT NOT NULL,
        label TEXT NOT NULL, deadline INTEGER, source TEXT, action TEXT,
        checked INTEGER NOT NULL, success INTEGER NOT NULL, state TEXT NOT NULL
    );
    CREATE TABLE desktop_alerts (
        conversation TEXT NOT NULL, deadline INTEGER NOT NULL, outcome TEXT NOT NULL,
        PRIMARY KEY(conversation,deadline)
    );"##,
    include_str!("decisions.sql"),
    include_str!("missions.sql"),
    include_str!("proofs.sql"),
    include_str!("review_requests.sql"),
    include_str!("review_tracking.sql"),
    include_str!("mission_activity.sql"),
    include_str!("mission_advice.sql"),
    include_str!("agent_dialogue.sql"),
    r##"CREATE TABLE decider_incidents (
        kind TEXT NOT NULL,
        item_key TEXT NOT NULL,
        generation TEXT NOT NULL,
        attempts INTEGER NOT NULL DEFAULT 0,
        handled_at TEXT,
        question_id TEXT,
        updated_at TEXT NOT NULL,
        PRIMARY KEY (kind, item_key, generation)
    );
    CREATE INDEX decider_incidents_open ON decider_incidents(kind, handled_at);
    ALTER TABLE desktop_turns ADD COLUMN steps TEXT;"##,
    r##"ALTER TABLE desktop_turns ADD COLUMN profile_id TEXT;
    ALTER TABLE desktop_turns ADD COLUMN profile_provider TEXT;
    ALTER TABLE desktop_turns ADD COLUMN profile_model TEXT;
    ALTER TABLE desktop_turns ADD COLUMN profile_fingerprint TEXT;
    ALTER TABLE desktop_turns ADD COLUMN profile_epoch TEXT CHECK (
        (profile_epoch IS NULL AND profile_id IS NULL AND profile_provider IS NULL
            AND profile_model IS NULL AND profile_fingerprint IS NULL)
        OR
        (profile_epoch IS NOT NULL AND profile_id IS NOT NULL AND profile_provider IS NOT NULL
            AND profile_model IS NOT NULL AND profile_fingerprint IS NOT NULL)
    );"##,
    r##"ALTER TABLE desktop_conversations ADD COLUMN fresh INTEGER NOT NULL DEFAULT 0;"##,
    r##"CREATE TABLE slack_tickets (
        thread TEXT PRIMARY KEY,
        channel TEXT NOT NULL,
        root_ts TEXT NOT NULL,
        created_at TEXT NOT NULL,
        state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending','done','unavailable')),
        attempted_at TEXT,
        settled_at TEXT
    );
    CREATE INDEX slack_tickets_pending ON slack_tickets(state);"##,
    r##"CREATE TABLE slack_origins (
        thread TEXT PRIMARY KEY,
        created_at TEXT NOT NULL
    );
    INSERT INTO slack_origins (thread, created_at) SELECT thread, created_at FROM slack_tickets;"##,
    r##"CREATE TABLE linear_fix_grants (
        ticket_id TEXT PRIMARY KEY,
        identifier TEXT NOT NULL,
        project TEXT NOT NULL,
        team TEXT NOT NULL,
        content TEXT NOT NULL,
        reopened INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL
    );"##,
    r##"ALTER TABLE slack_tickets ADD COLUMN fix_since TEXT;
    ALTER TABLE slack_tickets ADD COLUMN fix_direct INTEGER;
    ALTER TABLE slack_tickets ADD COLUMN fix_issue TEXT;
    ALTER TABLE slack_tickets ADD COLUMN fix_create TEXT CHECK (fix_create IN ('pending','created','found','absent'));
    ALTER TABLE slack_tickets ADD COLUMN fix_missed_at TEXT;
    ALTER TABLE slack_tickets ADD COLUMN fix_key TEXT;
    ALTER TABLE slack_tickets ADD COLUMN fix_url TEXT;
    ALTER TABLE slack_tickets ADD COLUMN fix_team TEXT;
    ALTER TABLE slack_tickets ADD COLUMN fix_title TEXT;
    ALTER TABLE slack_tickets ADD COLUMN fix_description TEXT;
    ALTER TABLE slack_tickets ADD COLUMN fix_take_at TEXT;
    ALTER TABLE slack_tickets ADD COLUMN fix_reply TEXT;
    ALTER TABLE slack_tickets ADD COLUMN fix_settled_at TEXT;
    ALTER TABLE linear_fix_grants ADD COLUMN grant_id TEXT;
    CREATE INDEX slack_tickets_root ON slack_tickets(channel, root_ts) WHERE state = 'pending';"##,
    r##"CREATE TABLE slack_review_retries (
        thread TEXT PRIMARY KEY REFERENCES slack_reviews(thread) ON DELETE CASCADE,
        attempt INTEGER NOT NULL,
        due_at TEXT,
        result TEXT NOT NULL,
        stale_report INTEGER NOT NULL DEFAULT 0,
        earlier TEXT NOT NULL DEFAULT '[]'
    );"##,
    include_str!("orders.sql"),
    include_str!("order_branch.sql"),
    include_str!("order_seen.sql"),
    include_str!("order_studies.sql"),
    include_str!("ticket_order.sql"),
    include_str!("dispatches.sql"),
    include_str!("slack_says.sql"),
    include_str!("dispatch_branch.sql"),
    include_str!("relay_go.sql"),
    include_str!("learning.sql"),
];

/// `SCHEMA_VERSION`.
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// How many pre-migration backups stay in `<data>/backups/`.
const MIGRATION_BACKUPS_KEPT: usize = 5;

/// Before an upgrade of an existing database, writes a durable, consistent
/// copy (`VACUUM INTO`, safe under WAL) to
/// `<dir>/backups/<file>.pre-<ms>-v<from>`, where `from` is the schema
/// version the copy itself holds. A newer copy replaces an older one of the
/// same `from`, so a restart loop after a failed migration cannot push the
/// first copy out; at most `MIGRATION_BACKUPS_KEPT` remain and the copy just
/// made is never evicted. A lock file, held by the caller until the
/// migration ends, serializes concurrent starts. A fresh,
/// current or newer database needs none. A failed copy or an unreadable
/// version refuses the migration: the file is then untouched.
pub(super) fn back_up_before_migration(
    conn: &Connection,
    path: &Path,
) -> Res<Option<std::fs::File>> {
    conn.busy_timeout(Duration::from_millis(2000))?;
    let probe = |conn: &Connection| -> Res<i64> {
        Ok(conn.pragma_query_value(None, "user_version", |row| row.get(0))?)
    };
    let upgrades = |version: i64| version > 0 && version < SCHEMA_VERSION;
    if !upgrades(probe(conn)?) {
        return Ok(None);
    }
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Ok(None);
    };
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let name = name.to_string_lossy();
    let backups = dir.join("backups");
    let io = |error: std::io::Error| Failure::Message(format!("{}: {error}", backups.display()));
    std::fs::create_dir_all(&backups).map_err(io)?;
    std::fs::File::open(dir)
        .and_then(|parent| parent.sync_all())
        .map_err(io)?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(backups.join(".lock"))
        .map_err(io)?;
    lock.lock().map_err(io)?;
    // Another start may have migrated while this one waited.
    if !upgrades(probe(conn)?) {
        return Ok(None);
    }
    let prefix = format!("{name}.pre-");
    let partial = backups.join(format!("{prefix}partial"));
    let _ = std::fs::remove_file(&partial);
    let copied = partial
        .to_str()
        .ok_or_else(|| Failure::Message("backup path is not UTF-8".to_string()))
        .and_then(|text| {
            conn.execute("VACUUM INTO ?", params![text])
                .map(|_| ())
                .map_err(Failure::Sql)
        })
        .and_then(|()| {
            // The snapshot's own version names the copy, whatever the probe saw.
            let copy = Connection::open_with_flags(&partial, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            probe(&copy)
        })
        .and_then(|held| {
            if held <= 0 {
                return Err(Failure::Message("the backup holds no schema".to_string()));
            }
            if !upgrades(held) {
                return Ok(None);
            }
            std::fs::File::open(&partial)
                .and_then(|file| file.sync_all())
                .map_err(io)?;
            let target = backups.join(format!("{prefix}{:013}-v{held}", now_ms()));
            std::fs::rename(&partial, &target).map_err(io)?;
            std::fs::File::open(&backups)
                .and_then(|dir| dir.sync_all())
                .map_err(io)?;
            Ok(Some((held, target)))
        });
    let (held, target) = match copied {
        Ok(Some(made)) => made,
        Ok(None) => {
            let _ = std::fs::remove_file(&partial);
            return Ok(Some(lock));
        }
        Err(error) => {
            let _ = std::fs::remove_file(&partial);
            return Err(error);
        }
    };
    // The copy is durable: pruning is best effort and never blocks the upgrade.
    let suffix = format!("-v{held}");
    let made = target
        .file_name()
        .map(|made| made.to_string_lossy().into_owned());
    let mut found: Vec<String> = std::fs::read_dir(&backups)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            entry.file_type().ok()?.is_file().then_some(())?;
            entry.file_name().into_string().ok()
        })
        .filter(|entry| Some(entry) != made.as_ref() && is_pre_migration_backup(entry, &prefix))
        .collect();
    found.sort();
    let (same, kept): (Vec<String>, Vec<String>) = found
        .into_iter()
        .partition(|entry| entry.ends_with(&suffix));
    for old in same {
        let _ = std::fs::remove_file(backups.join(old));
    }
    let stale = kept.len().saturating_sub(MIGRATION_BACKUPS_KEPT - 1);
    for old in &kept[..stale] {
        let _ = std::fs::remove_file(backups.join(old));
    }
    Ok(Some(lock))
}

/// `<prefix><13 digits>-v<n>`: the names this module wrote, nothing else.
fn is_pre_migration_backup(entry: &str, prefix: &str) -> bool {
    let Some(rest) = entry.strip_prefix(prefix).map(str::as_bytes) else {
        return false;
    };
    rest.len() > 15
        && rest[..13].iter().all(u8::is_ascii_digit)
        && rest[13..15] == *b"-v"
        && rest[15..].iter().all(u8::is_ascii_digit)
}

pub(super) fn migrate(conn: &Connection) -> Res<()> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version > SCHEMA_VERSION {
        return Err(Failure::Storage(StorageError::new(format!(
            "storage: fleet.sqlite has schema version {version}, newer than this daemon's {SCHEMA_VERSION}"
        ))));
    }
    conn.execute_batch("PRAGMA foreign_keys = OFF")?;
    for next in version..SCHEMA_VERSION {
        transaction(conn, true, || {
            let migration = usize::try_from(next)
                .ok()
                .and_then(|index| MIGRATIONS.get(index))
                .copied()
                .unwrap_or("");
            conn.execute_batch(migration)?;
            if next + 1 == 109 {
                learning::bind_legacy_checkouts(conn)?;
            }
            let mut check = conn.prepare("PRAGMA foreign_key_check")?;
            let broken = check.query_map([], |_| Ok(()))?.count();
            drop(check);
            if broken > 0 {
                return Err(Failure::Storage(StorageError::new(format!(
                    "storage: migration {} breaks {broken} foreign keys",
                    next + 1
                ))));
            }
            conn.execute_batch(&format!("PRAGMA user_version = {}", next + 1))?;
            Ok(())
        })?;
    }
    conn.execute_batch("PRAGMA foreign_keys = ON")?;
    Ok(())
}
