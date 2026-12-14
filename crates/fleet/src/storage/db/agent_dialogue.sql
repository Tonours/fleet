CREATE TABLE desktop_agent_messages (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    operation TEXT NOT NULL UNIQUE,
    wake TEXT NOT NULL UNIQUE,
    mission TEXT NOT NULL,
    thread TEXT NOT NULL,
    generation TEXT NOT NULL,
    message TEXT NOT NULL,
    sent INTEGER NOT NULL,
    received INTEGER,
    reply TEXT,
    answered INTEGER,
    CHECK ((reply IS NULL) = (answered IS NULL)),
    CHECK (answered IS NULL OR received IS NOT NULL)
);
CREATE INDEX desktop_agent_history ON desktop_agent_messages(thread,generation,seq);
CREATE INDEX journal_thread_seq ON journal(thread,seq);
