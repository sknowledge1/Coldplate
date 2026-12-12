CREATE TABLE IF NOT EXISTS weekly (
    week TEXT NOT NULL,
    category TEXT NOT NULL,
    name TEXT NOT NULL,
    version TEXT NOT NULL,
    reports INTEGER NOT NULL,
    PRIMARY KEY (week, category, name, version)
) WITHOUT ROWID;
