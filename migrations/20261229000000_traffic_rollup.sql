CREATE TABLE traffic_rollup (
    dim TEXT NOT NULL,
    hour INTEGER NOT NULL,
    host TEXT NOT NULL,
    name TEXT NOT NULL,
    value TEXT NOT NULL,
    hits INTEGER NOT NULL,
    bytes INTEGER NOT NULL,
    PRIMARY KEY (dim, hour, host, name, value)
) WITHOUT ROWID;
