-- A library of Chilpa 0.1.5 (version 60), written by the released chiltuipa 0.2.0: three records of three made-up
-- songs were read, three of them played, two given stars, one a heart, and a playlist made. The rows are as that
-- program left them; only the music folder is a placeholder, @MUSIC@, and the playlist's random key a plain one. Read by tests/old_library.rs.
PRAGMA journal_mode = WAL;
BEGIN;
CREATE TABLE sources (
    id          INTEGER PRIMARY KEY,
    provider    TEXT NOT NULL,
    instance    TEXT NOT NULL,
    label       TEXT NOT NULL DEFAULT '', icon TEXT NOT NULL DEFAULT '', kind TEXT NOT NULL DEFAULT 'service'
    CHECK (kind IN ('local', 'server', 'service')), reachable INTEGER NOT NULL DEFAULT 1, enabled INTEGER NOT NULL DEFAULT 1,
    UNIQUE (provider, instance)
);
CREATE TABLE roots (
    id          INTEGER PRIMARY KEY,
    source_id   INTEGER NOT NULL REFERENCES sources(id),
    path        TEXT NOT NULL UNIQUE,
    last_scan   INTEGER,
    reachable   INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE artists (
    id          INTEGER PRIMARY KEY,
    name        TEXT NOT NULL,
    mbid        TEXT,
    UNIQUE (name, mbid)
);
CREATE TABLE albums (
    id            INTEGER PRIMARY KEY,
    title         TEXT NOT NULL,
    album_artist  TEXT NOT NULL DEFAULT '',
    mbid          TEXT,
    year          INTEGER,
    artwork_path  TEXT, folder TEXT NOT NULL DEFAULT '', version_key TEXT NOT NULL DEFAULT '',
    UNIQUE (title, album_artist, mbid)
);
CREATE TABLE scanned_files (
    id          INTEGER PRIMARY KEY,
    root_id     INTEGER NOT NULL REFERENCES roots(id),
    path        TEXT NOT NULL UNIQUE,
    -- In nanoseconds: in seconds, two changes inside the same second look
    -- identical.
    mtime       INTEGER NOT NULL,
    size        INTEGER NOT NULL,
    inode       INTEGER,
    track_id    INTEGER REFERENCES tracks(id),
    scanned_at  INTEGER NOT NULL
, container TEXT);
CREATE TABLE play_events (
    id            INTEGER PRIMARY KEY,
    track_id      INTEGER REFERENCES tracks(id),
    source_id     INTEGER REFERENCES sources(id),
    started_at    INTEGER NOT NULL,
    -- How much actually played, in delivered milliseconds.
    played_ms     INTEGER NOT NULL,
    -- The duration the track had, so whether it was listened to whole is known.
    duration_ms   INTEGER NOT NULL DEFAULT 0,
    -- 1 if the user skipped it.
    skipped       INTEGER NOT NULL DEFAULT 0,
    -- What it went out as: the real format and whether it was bit-perfect.
    sample_rate_hz INTEGER,
    bit_depth      INTEGER,
    bit_perfect    INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE playlists (
    id           INTEGER PRIMARY KEY,
    source_id    INTEGER NOT NULL REFERENCES sources(id),
    external_id  TEXT,
    name         TEXT NOT NULL,
    description  TEXT NOT NULL DEFAULT '',
    artwork_path TEXT,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL, folder_id INTEGER REFERENCES playlist_folders(id) ON DELETE SET NULL, play_count INTEGER NOT NULL DEFAULT 0, custom_position INTEGER NOT NULL DEFAULT 0, visible_sidebar INTEGER NOT NULL DEFAULT 1, writable INTEGER NOT NULL DEFAULT 0, last_played_at INTEGER, left_out INTEGER NOT NULL DEFAULT 0, unsent INTEGER NOT NULL DEFAULT 0,
    UNIQUE (source_id, external_id)
);
CREATE TABLE playlist_tracks (
    playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    track_id    INTEGER REFERENCES tracks(id),
    -- What the list says goes here, even when the track is not in the
    -- library: a local path, or the id its source gives it.
    external_id TEXT NOT NULL DEFAULT '', source_id INTEGER REFERENCES sources(id),
    PRIMARY KEY (playlist_id, position)
);
CREATE TABLE genres (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE
);
CREATE TABLE track_genres (
    track_id INTEGER NOT NULL REFERENCES tracks(id),
    genre_id INTEGER NOT NULL REFERENCES genres(id),
    PRIMARY KEY (track_id, genre_id)
);
CREATE TABLE album_rollup (
    album_id    INTEGER PRIMARY KEY REFERENCES albums(id) ON DELETE CASCADE,
    -- Plays that count as a listen, by the same rule the queries used:
    -- a track with no known duration, or one played at least halfway.
    plays       INTEGER NOT NULL DEFAULT 0,
    last_played INTEGER,
    -- The newest `added_at` of any of its tracks, which is what "recently
    -- added" means to someone looking at a grid of albums.
    added_at    INTEGER NOT NULL DEFAULT 0,
    -- How many of its tracks are where they said they were. It is here so
    -- the grid does not run a subquery per row and the artists view
    -- aggregates over albums instead of over every track in the library.
    present_tracks INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE track_rollup (
    track_id     INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
    plays        INTEGER NOT NULL DEFAULT 0,
    last_played  INTEGER,
    last_touched INTEGER
);
CREATE TABLE "audio_features" (
    track_id         INTEGER NOT NULL REFERENCES tracks(id),
    analyzer         TEXT NOT NULL,
    version          INTEGER NOT NULL,
    bpm              REAL,
    tempo_confidence REAL,
    musical_key      TEXT,
    energy           REAL,
    loudness_lufs    REAL,
    intro_ms         INTEGER,
    outro_ms         INTEGER,
    analyzed_at      INTEGER NOT NULL,
    PRIMARY KEY (track_id, analyzer)
);
CREATE TABLE library_totals (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    plays       INTEGER NOT NULL DEFAULT 0,
    listened_ms INTEGER NOT NULL DEFAULT 0,
    tracks      INTEGER NOT NULL DEFAULT 0,
    skips       INTEGER NOT NULL DEFAULT 0,
    bit_perfect INTEGER NOT NULL DEFAULT 0,
    since       INTEGER
);
CREATE VIRTUAL TABLE track_search USING fts5(
    title, artist, album, genres,
    tokenize = 'unicode61 remove_diacritics 2',
    prefix = '2 3 4 5 6 7'
);
CREATE TABLE album_favorites (
    album_id INTEGER PRIMARY KEY REFERENCES albums(id) ON DELETE CASCADE,
    added_at INTEGER NOT NULL
);
CREATE TABLE playlist_folders (
    id         INTEGER PRIMARY KEY,
    name       TEXT NOT NULL,
    color      TEXT NOT NULL DEFAULT 'accent',
    position   INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE playlist_tags (
    playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    tag         TEXT NOT NULL COLLATE NOCASE,
    PRIMARY KEY (playlist_id, tag)
);
CREATE TABLE track_favorites (
    track_id INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
    added_at INTEGER NOT NULL
);
CREATE TABLE sidecars (
    path    TEXT PRIMARY KEY,
    mtime   INTEGER NOT NULL,
    size    INTEGER NOT NULL,
    seen_at INTEGER NOT NULL
);
CREATE TABLE album_preferences (
    group_key TEXT PRIMARY KEY,
    album_id INTEGER NOT NULL REFERENCES albums(id) ON DELETE CASCADE
);
CREATE TABLE album_presentation (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    grouped INTEGER NOT NULL DEFAULT 1,
    repaired INTEGER NOT NULL DEFAULT 0
, artist_grouped INTEGER NOT NULL DEFAULT 1);
CREATE TABLE album_members (
    album_id INTEGER NOT NULL REFERENCES albums(id) ON DELETE CASCADE,
    track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    artist TEXT NOT NULL COLLATE NOCASE,
    PRIMARY KEY (track_id, artist)
) WITHOUT ROWID;
CREATE TABLE album_artist_rollup (
    album_id INTEGER NOT NULL REFERENCES albums(id) ON DELETE CASCADE,
    artist TEXT NOT NULL COLLATE NOCASE,
    tracks INTEGER NOT NULL,
    PRIMARY KEY (album_id, artist)
) WITHOUT ROWID;
CREATE TABLE rating_clock (id INTEGER PRIMARY KEY CHECK(id = 1), revision INTEGER NOT NULL);
CREATE TABLE track_ratings (
    track_id INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
    stars INTEGER NOT NULL CHECK(stars BETWEEN 0 AND 5),
    revision INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE album_ratings (
    album_id INTEGER PRIMARY KEY REFERENCES albums(id) ON DELETE CASCADE,
    stars INTEGER NOT NULL CHECK(stars BETWEEN 0 AND 5),
    revision INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE play_context (
    event_id INTEGER PRIMARY KEY REFERENCES play_events(id) ON DELETE CASCADE,
    external_id TEXT NOT NULL DEFAULT '',
    album_external_id TEXT NOT NULL DEFAULT '',
    album_id INTEGER,
    title TEXT NOT NULL DEFAULT '',
    artist TEXT NOT NULL DEFAULT '',
    album TEXT NOT NULL DEFAULT '',
    album_artist TEXT NOT NULL DEFAULT '',
    utc_offset_seconds INTEGER CHECK(utc_offset_seconds BETWEEN -86400 AND 86400),
    backfilled INTEGER NOT NULL DEFAULT 0 CHECK(backfilled IN (0, 1))
, artwork_path TEXT NOT NULL DEFAULT '');
CREATE TABLE play_genres (
    event_id INTEGER NOT NULL REFERENCES play_events(id) ON DELETE CASCADE,
    genre TEXT NOT NULL COLLATE NOCASE,
    PRIMARY KEY(event_id, genre)
);
CREATE TABLE servers (
    source_id  INTEGER PRIMARY KEY REFERENCES sources(id) ON DELETE CASCADE,
    address    TEXT NOT NULL,
    account    TEXT NOT NULL DEFAULT '',
    -- The server's own id, to refuse adding it twice. Empty when it has none.
    identity   TEXT NOT NULL DEFAULT '',
    -- What it says it is, for the window: "Navidrome 0.64.2".
    product    TEXT NOT NULL DEFAULT '',
    -- The libraries of the server that come in, as JSON.
    libraries  TEXT NOT NULL DEFAULT '[]',
    -- What only its protocol needs, as JSON.
    details    TEXT NOT NULL DEFAULT '{}',
    added_at   INTEGER NOT NULL,
    -- When a sync last finished. A sync that was cut off does not count.
    synced_at  INTEGER,
    generation INTEGER NOT NULL DEFAULT 0
, session_revision INTEGER NOT NULL DEFAULT 0, offline_folder TEXT NOT NULL DEFAULT '');
CREATE TABLE server_covers (
    album_id INTEGER PRIMARY KEY REFERENCES albums(id) ON DELETE CASCADE,
    cover    TEXT NOT NULL,
    fetched  INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE credit_parts (
    credit   TEXT NOT NULL COLLATE NOCASE,
    position INTEGER NOT NULL,
    name     TEXT NOT NULL COLLATE NOCASE,
    origin   TEXT NOT NULL CHECK (origin IN ('stated', 'matched')),
    PRIMARY KEY (credit, position)
) WITHOUT ROWID;
CREATE TABLE playlist_ratings (
    playlist_id INTEGER PRIMARY KEY REFERENCES playlists(id) ON DELETE CASCADE,
    stars INTEGER NOT NULL CHECK(stars BETWEEN 0 AND 5),
    revision INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE playlist_favorites (
    playlist_id INTEGER PRIMARY KEY REFERENCES playlists(id) ON DELETE CASCADE,
    added_at INTEGER NOT NULL
);
CREATE TABLE artist_favorites (
    folded   TEXT PRIMARY KEY,
    name     TEXT NOT NULL,
    added_at INTEGER NOT NULL
);
CREATE TABLE source_saved (
    source      TEXT NOT NULL,
    external_id TEXT NOT NULL,
    title       TEXT NOT NULL,
    subtitle    TEXT NOT NULL DEFAULT '',
    image_url   TEXT NOT NULL DEFAULT '',
    kind        TEXT NOT NULL,
    live        INTEGER NOT NULL DEFAULT 0,
    saved_at    INTEGER NOT NULL,
    PRIMARY KEY (source, external_id)
);
CREATE TABLE source_progress (
    source      TEXT NOT NULL,
    external_id TEXT NOT NULL,
    title       TEXT NOT NULL,
    subtitle    TEXT NOT NULL DEFAULT '',
    image_url   TEXT NOT NULL DEFAULT '',
    duration_ms INTEGER NOT NULL DEFAULT 0,
    position_ms INTEGER NOT NULL DEFAULT 0,
    played      INTEGER NOT NULL DEFAULT 0,
    updated_at  INTEGER NOT NULL,
    PRIMARY KEY (source, external_id)
);
CREATE TABLE external_ratings (
    source TEXT NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('track', 'album', 'playlist')),
    external_id TEXT NOT NULL,
    stars INTEGER NOT NULL CHECK(stars BETWEEN 0 AND 5),
    revision INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (source, kind, external_id)
);
CREATE TABLE composers (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE
);
CREATE TABLE track_composers (
    track_id    INTEGER NOT NULL REFERENCES tracks(id),
    composer_id INTEGER NOT NULL REFERENCES composers(id),
    PRIMARY KEY (track_id, composer_id)
);
CREATE TABLE album_artwork (
    album_id INTEGER PRIMARY KEY REFERENCES albums(id) ON DELETE CASCADE,
    path     TEXT NOT NULL
);
CREATE TABLE artist_artwork (
    folded TEXT PRIMARY KEY,
    path   TEXT NOT NULL
);
CREATE TABLE remote_artwork (
    origin   TEXT NOT NULL,
    identity TEXT NOT NULL,
    path     TEXT NOT NULL,
    PRIMARY KEY (origin, identity)
);
CREATE TABLE mood_features (
    track_id       INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    analyzer       TEXT NOT NULL,
    version        INTEGER NOT NULL,
    mood_happy     REAL NOT NULL,
    mood_sad       REAL NOT NULL,
    mood_relaxed   REAL NOT NULL,
    mood_aggressive REAL NOT NULL,
    mood_party     REAL NOT NULL,
    danceability   REAL NOT NULL,
    embedding      BLOB NOT NULL,
    analyzed_at    INTEGER NOT NULL,
    PRIMARY KEY (track_id, analyzer)
);
CREATE TABLE analysis_runs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    analyzer TEXT NOT NULL,
    version INTEGER NOT NULL,
    folder TEXT,
    started_at INTEGER NOT NULL,
    finished_at INTEGER,
    state TEXT NOT NULL DEFAULT 'running',
    total INTEGER NOT NULL,
    previous INTEGER NOT NULL,
    processed INTEGER NOT NULL DEFAULT 0,
    saved INTEGER NOT NULL DEFAULT 0,
    failed INTEGER NOT NULL DEFAULT 0,
    error TEXT NOT NULL DEFAULT ''
);
CREATE TABLE analysis_results (
    run_id INTEGER NOT NULL REFERENCES analysis_runs(id) ON DELETE CASCADE,
    track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    state TEXT NOT NULL,
    analyzed_at INTEGER NOT NULL,
    PRIMARY KEY (run_id, track_id)
);
CREATE TABLE version_catalog_revision (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    revision INTEGER NOT NULL
);
CREATE TABLE metadata_cache (
    key TEXT PRIMARY KEY,
    fetched_at INTEGER NOT NULL,
    bytes INTEGER NOT NULL,
    document TEXT NOT NULL
);
CREATE TABLE contributors (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL
);
CREATE TABLE metadata_contributions (
    cache_key TEXT NOT NULL REFERENCES metadata_cache(key) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    contributor_id TEXT NOT NULL REFERENCES contributors(id),
    credited_name TEXT NOT NULL,
    role TEXT NOT NULL,
    relation TEXT NOT NULL,
    attributes TEXT NOT NULL,
    scope TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    entity_title TEXT NOT NULL,
    PRIMARY KEY(cache_key, position)
);
CREATE TABLE playlist_sync_keys (
    playlist_id INTEGER PRIMARY KEY REFERENCES playlists(id) ON DELETE CASCADE,
    key TEXT NOT NULL UNIQUE
);
CREATE TABLE source_overlay (
    source_id  INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    scope      TEXT NOT NULL CHECK (scope IN ('album', 'track')),
    key        TEXT NOT NULL,
    document   TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (source_id, scope, key)
);
CREATE TABLE offline_audio (
    key TEXT PRIMARY KEY,
    source_id INTEGER NOT NULL,
    account TEXT NOT NULL,
    identity TEXT NOT NULL,
    entry TEXT NOT NULL,
    revision TEXT NOT NULL,
    profile TEXT NOT NULL DEFAULT 'original',
    path TEXT NOT NULL,
    bytes INTEGER NOT NULL DEFAULT 0 CHECK(bytes >= 0),
    checksum TEXT NOT NULL DEFAULT '',
    content_type TEXT NOT NULL DEFAULT '',
    codec TEXT NOT NULL DEFAULT '',
    extension TEXT NOT NULL DEFAULT '',
    validator TEXT NOT NULL DEFAULT '',
    state TEXT NOT NULL DEFAULT 'queued',
    error TEXT NOT NULL DEFAULT '',
    changed_at INTEGER NOT NULL DEFAULT 0,
    UNIQUE(source_id, account, identity, entry, revision, profile)
);
CREATE TABLE offline_collections (
    collection TEXT NOT NULL,
    key TEXT NOT NULL REFERENCES offline_audio(key),
    PRIMARY KEY(collection, key)
);
CREATE TABLE rating_origins (
    origin      TEXT PRIMARY KEY,
    enabled     INTEGER NOT NULL DEFAULT 1,
    tracks_at   INTEGER,
    albums_at   INTEGER
);
CREATE TABLE remote_ratings (
    origin      TEXT NOT NULL,
    kind        TEXT NOT NULL CHECK(kind IN ('track', 'album')),
    external_id TEXT NOT NULL,
    raw         REAL NOT NULL,
    read_at     INTEGER NOT NULL DEFAULT 0,
    sent_ms     INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (origin, kind, external_id)
);
CREATE TABLE rating_outbox (
    origin      TEXT NOT NULL,
    kind        TEXT NOT NULL CHECK(kind IN ('track', 'album')),
    external_id TEXT NOT NULL,
    stars       INTEGER NOT NULL CHECK(stars BETWEEN 0 AND 5),
    asked       INTEGER NOT NULL,
    attempts    INTEGER NOT NULL DEFAULT 0,
    next_at     INTEGER NOT NULL DEFAULT 0,
    error       TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (origin, kind, external_id)
);
CREATE TABLE favorite_origins (
    origin    TEXT PRIMARY KEY,
    enabled   INTEGER NOT NULL DEFAULT 1,
    tracks_at INTEGER,
    albums_at INTEGER
);
CREATE TABLE remote_favorites (
    origin      TEXT NOT NULL,
    kind        TEXT NOT NULL CHECK(kind IN ('track', 'album')),
    external_id TEXT NOT NULL,
    favorite    INTEGER NOT NULL CHECK(favorite IN (0, 1)),
    read_at     INTEGER NOT NULL DEFAULT 0,
    sent_ms     INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (origin, kind, external_id)
);
CREATE TABLE favorite_outbox (
    origin      TEXT NOT NULL,
    kind        TEXT NOT NULL CHECK(kind IN ('track', 'album')),
    external_id TEXT NOT NULL,
    favorite    INTEGER NOT NULL CHECK(favorite IN (0, 1)),
    asked       INTEGER NOT NULL,
    attempts    INTEGER NOT NULL DEFAULT 0,
    next_at     INTEGER NOT NULL DEFAULT 0,
    error       TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (origin, kind, external_id)
);
CREATE TABLE favorite_clock (id INTEGER PRIMARY KEY CHECK(id = 1), revision INTEGER NOT NULL);
CREATE TABLE local_release_members (
    track_id INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
    group_key TEXT NOT NULL,
    title TEXT NOT NULL,
    artist TEXT NOT NULL,
    evidence TEXT NOT NULL
);
CREATE TABLE "tracks" (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    source_id      INTEGER NOT NULL REFERENCES sources(id),
    external_id    TEXT NOT NULL,
    title          TEXT NOT NULL,
    artist         TEXT NOT NULL DEFAULT '',
    album_id       INTEGER REFERENCES albums(id),
    track_number   INTEGER,
    disc_number    INTEGER,
    duration_ms    INTEGER NOT NULL DEFAULT 0,
    sample_rate_hz INTEGER,
    bit_depth      INTEGER,
    channels       INTEGER,
    codec          TEXT,
    isrc           TEXT,
    recording_mbid TEXT,
    present        INTEGER NOT NULL DEFAULT 1,
    added_at       INTEGER NOT NULL,
    album_credit   TEXT NOT NULL DEFAULT '',
    album_title    TEXT NOT NULL DEFAULT '',
    disc_total     INTEGER,
    release_part   TEXT NOT NULL DEFAULT '',
    release_disc   INTEGER,
    release_year   INTEGER,
    release_artwork TEXT,
    release_evidence_read INTEGER NOT NULL DEFAULT 0,
    reachable      INTEGER NOT NULL DEFAULT 1,
    sync_generation INTEGER,
    revision       TEXT,
    label          TEXT,
    explicit       INTEGER,
    release_date   TEXT,
    disc_subtitle  TEXT,
    work           TEXT, replaygain_track REAL, replaygain_track_peak REAL, replaygain_album REAL, replaygain_album_peak REAL, loudness_read INTEGER NOT NULL DEFAULT 0,
    UNIQUE (source_id, external_id)
);
CREATE TABLE removed_tracks (
    track_id    INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
    was_present INTEGER NOT NULL,
    removed_at  INTEGER NOT NULL
);
CREATE TABLE tags (
    id         INTEGER PRIMARY KEY,
    name       TEXT NOT NULL,
    grp        TEXT NOT NULL DEFAULT 'mine'
               CHECK (grp IN ('mine', 'mood', 'style', 'occasion')),
    word_key  TEXT UNIQUE,
    created_at INTEGER NOT NULL
);
CREATE TABLE track_tags (
    tag_id   INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    origin   TEXT NOT NULL DEFAULT 'hand' CHECK (origin IN ('hand', 'accepted')),
    added_at INTEGER NOT NULL,
    PRIMARY KEY (tag_id, track_id)
) WITHOUT ROWID;
CREATE TABLE album_tags (
    tag_id   INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    album_id INTEGER NOT NULL REFERENCES albums(id) ON DELETE CASCADE,
    origin   TEXT NOT NULL DEFAULT 'hand' CHECK (origin IN ('hand', 'accepted')),
    added_at INTEGER NOT NULL,
    PRIMARY KEY (tag_id, album_id)
) WITHOUT ROWID;
CREATE TABLE source_tags (
    tag_id      INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    source      TEXT NOT NULL,
    kind        TEXT NOT NULL CHECK (kind IN ('track', 'album')),
    external_id TEXT NOT NULL,
    isrc        TEXT,
    origin      TEXT NOT NULL DEFAULT 'hand' CHECK (origin IN ('hand', 'accepted')),
    added_at    INTEGER NOT NULL,
    PRIMARY KEY (tag_id, source, kind, external_id)
) WITHOUT ROWID;
CREATE TABLE tag_dismissed (
    tag_key      TEXT NOT NULL,
    target       TEXT NOT NULL,
    dismissed_at INTEGER NOT NULL,
    PRIMARY KEY (tag_key, target)
) WITHOUT ROWID;
CREATE TABLE tag_lists (
    playlist_id INTEGER PRIMARY KEY REFERENCES playlists(id) ON DELETE CASCADE,
    all_of      TEXT NOT NULL DEFAULT '[]',
    any_of      TEXT NOT NULL DEFAULT '[]',
    none_of     TEXT NOT NULL DEFAULT '[]',
    minutes     INTEGER,
    per_artist  INTEGER
);
INSERT INTO sources(id,provider,instance,label,icon,kind,reachable,enabled) VALUES
(1,'local','default','','','local',1,1);
INSERT INTO roots(id,source_id,path,last_scan,reachable) VALUES
(1,1,'@MUSIC@',1798651119,1);
INSERT INTO albums(id,title,album_artist,mbid,year,artwork_path,folder,version_key) VALUES
(1,'Morning Field','Anna Bell',NULL,2020,NULL,'@MUSIC@/Anna Bell/Morning Field','release:1:13:Morning Field@MUSIC@/Anna Bell/Morning Field'),
(2,'Tides','Old Harbour',NULL,1998,NULL,'@MUSIC@/Old Harbour/Tides','release:1:5:Tides@MUSIC@/Old Harbour/Tides'),
(3,'Stones','夜の庭園',NULL,2023,NULL,'@MUSIC@/夜の庭園/Stones','release:1:6:Stones@MUSIC@/夜の庭園/Stones');
INSERT INTO scanned_files(id,root_id,path,mtime,size,inode,track_id,scanned_at,container) VALUES
(1,1,'@MUSIC@/Anna Bell/Morning Field/1 Dew.wav',1798651119054904033,64240,690067132,1,1798651119,NULL),
(2,1,'@MUSIC@/Anna Bell/Morning Field/2 Gate.wav',1798651119055122589,64242,690143180,2,1798651119,NULL),
(3,1,'@MUSIC@/Anna Bell/Morning Field/3 Lark.wav',1798651119055311874,64242,690169581,3,1798651119,NULL),
(4,1,'@MUSIC@/Old Harbour/Tides/1 Ebb.wav',1798651119056160985,64232,1222875456,4,1798651119,NULL),
(5,1,'@MUSIC@/Old Harbour/Tides/2 Flood.wav',1798651119056337304,64236,1222875548,5,1798651119,NULL),
(6,1,'@MUSIC@/Old Harbour/Tides/3 Slack.wav',1798651119056525643,64236,1223147266,6,1798651119,NULL),
(7,1,'@MUSIC@/夜の庭園/Stones/1 Moss.wav',1798651119055574612,64208,960239604,7,1798651119,NULL),
(8,1,'@MUSIC@/夜の庭園/Stones/2 Lantern.wav',1798651119055754164,64214,960239607,8,1798651119,NULL),
(9,1,'@MUSIC@/夜の庭園/Stones/3 Rain.wav',1798651119055933291,64208,960239608,9,1798651119,NULL);
INSERT INTO play_events(id,track_id,source_id,started_at,played_ms,duration_ms,skipped,sample_rate_hz,bit_depth,bit_perfect) VALUES
(1,1,1,1798651139,2000,2000,0,8000,16,1),
(2,2,1,1798651141,2000,2000,0,8000,16,1),
(3,3,1,1798651143,2000,2000,0,8000,16,1),
(4,1,1,1798651160,2000,2000,0,8000,16,1),
(5,2,1,1798651162,2000,2000,0,8000,16,1),
(6,3,1,1798651164,2000,2000,0,8000,16,1);
INSERT INTO playlists(id,source_id,external_id,name,description,artwork_path,created_at,updated_at,folder_id,play_count,custom_position,visible_sidebar,writable,last_played_at,left_out,unsent) VALUES
(1,1,NULL,'Morning List','',NULL,1798651151,1798651162,NULL,0,0,1,1,NULL,0,0);
INSERT INTO playlist_tracks(playlist_id,position,track_id,external_id,source_id) VALUES
(1,0,2,'@MUSIC@/Anna Bell/Morning Field/2 Gate.wav',1),
(1,1,1,'@MUSIC@/Anna Bell/Morning Field/1 Dew.wav',1),
(1,2,3,'@MUSIC@/Anna Bell/Morning Field/3 Lark.wav',1);
INSERT INTO genres(id,name) VALUES
(1,'Folk');
INSERT INTO track_genres(track_id,genre_id) VALUES
(1,1),
(2,1),
(3,1),
(4,1),
(5,1),
(6,1),
(7,1),
(8,1),
(9,1);
INSERT INTO album_rollup(album_id,plays,last_played,added_at,present_tracks) VALUES
(1,6,1798651164,1798651119,3),
(2,0,NULL,1798651119,3),
(3,0,NULL,1798651119,3);
INSERT INTO track_rollup(track_id,plays,last_played,last_touched) VALUES
(1,2,1798651160,1798651160),
(2,2,1798651162,1798651162),
(3,2,1798651164,1798651164);
INSERT INTO library_totals(id,plays,listened_ms,tracks,skips,bit_perfect,since) VALUES
(1,6,12000,3,0,6,1798651139);
INSERT INTO track_favorites(track_id,added_at) VALUES
(1,1798651161);
INSERT INTO album_presentation(id,grouped,repaired,artist_grouped) VALUES
(1,1,0,1);
INSERT INTO album_members(album_id,track_id,artist) VALUES
(1,1,'Anna Bell'),
(1,2,'Anna Bell'),
(1,3,'Anna Bell'),
(2,4,'Old Harbour'),
(2,5,'Old Harbour'),
(2,6,'Old Harbour'),
(3,7,'夜の庭園'),
(3,8,'夜の庭園'),
(3,9,'夜の庭園');
INSERT INTO album_artist_rollup(album_id,artist,tracks) VALUES
(1,'Anna Bell',3),
(2,'Old Harbour',3),
(3,'夜の庭園',3);
INSERT INTO rating_clock(id,revision) VALUES
(1,2);
INSERT INTO track_ratings(track_id,stars,revision,updated_at) VALUES
(1,5,1,1798651145),
(2,3,2,1798651147);
INSERT INTO play_context(event_id,external_id,album_external_id,album_id,title,artist,album,album_artist,utc_offset_seconds,backfilled,artwork_path) VALUES
(1,'@MUSIC@/Anna Bell/Morning Field/1 Dew.wav','',1,'Dew','Anna Bell','Morning Field','Anna Bell',0,0,''),
(2,'@MUSIC@/Anna Bell/Morning Field/2 Gate.wav','',1,'Gate','Anna Bell','Morning Field','Anna Bell',0,0,''),
(3,'@MUSIC@/Anna Bell/Morning Field/3 Lark.wav','',1,'Lark','Anna Bell','Morning Field','Anna Bell',0,0,''),
(4,'@MUSIC@/Anna Bell/Morning Field/1 Dew.wav','',1,'Dew','Anna Bell','Morning Field','Anna Bell',0,0,''),
(5,'@MUSIC@/Anna Bell/Morning Field/2 Gate.wav','',1,'Gate','Anna Bell','Morning Field','Anna Bell',0,0,''),
(6,'@MUSIC@/Anna Bell/Morning Field/3 Lark.wav','',1,'Lark','Anna Bell','Morning Field','Anna Bell',0,0,'');
INSERT INTO play_genres(event_id,genre) VALUES
(1,'Folk'),
(2,'Folk'),
(3,'Folk'),
(4,'Folk'),
(5,'Folk'),
(6,'Folk');
INSERT INTO version_catalog_revision(id,revision) VALUES
(1,50);
INSERT INTO playlist_sync_keys(playlist_id,key) VALUES
(1,'00000000000000000000000000000001');
INSERT INTO favorite_clock(id,revision) VALUES
(1,0);
INSERT INTO tracks(id,source_id,external_id,title,artist,album_id,track_number,disc_number,duration_ms,sample_rate_hz,bit_depth,channels,codec,isrc,recording_mbid,present,added_at,album_credit,album_title,disc_total,release_part,release_disc,release_year,release_artwork,release_evidence_read,reachable,sync_generation,revision,label,explicit,release_date,disc_subtitle,work,replaygain_track,replaygain_track_peak,replaygain_album,replaygain_album_peak,loudness_read) VALUES
(1,1,'@MUSIC@/Anna Bell/Morning Field/1 Dew.wav','Dew','Anna Bell',1,1,NULL,2000,8000,16,2,NULL,NULL,NULL,1,1798651119,'Anna Bell','Morning Field',NULL,'@MUSIC@/Anna Bell/Morning Field',NULL,2020,NULL,1,1,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,0),
(2,1,'@MUSIC@/Anna Bell/Morning Field/2 Gate.wav','Gate','Anna Bell',1,2,NULL,2000,8000,16,2,NULL,NULL,NULL,1,1798651119,'Anna Bell','Morning Field',NULL,'@MUSIC@/Anna Bell/Morning Field',NULL,2020,NULL,1,1,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,0),
(3,1,'@MUSIC@/Anna Bell/Morning Field/3 Lark.wav','Lark','Anna Bell',1,3,NULL,2000,8000,16,2,NULL,NULL,NULL,1,1798651119,'Anna Bell','Morning Field',NULL,'@MUSIC@/Anna Bell/Morning Field',NULL,2020,NULL,1,1,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,0),
(4,1,'@MUSIC@/Old Harbour/Tides/1 Ebb.wav','Ebb','Old Harbour',2,1,NULL,2000,8000,16,2,NULL,NULL,NULL,1,1798651119,'Old Harbour','Tides',NULL,'@MUSIC@/Old Harbour/Tides',NULL,1998,NULL,1,1,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,0),
(5,1,'@MUSIC@/Old Harbour/Tides/2 Flood.wav','Flood','Old Harbour',2,2,NULL,2000,8000,16,2,NULL,NULL,NULL,1,1798651119,'Old Harbour','Tides',NULL,'@MUSIC@/Old Harbour/Tides',NULL,1998,NULL,1,1,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,0),
(6,1,'@MUSIC@/Old Harbour/Tides/3 Slack.wav','Slack','Old Harbour',2,3,NULL,2000,8000,16,2,NULL,NULL,NULL,1,1798651119,'Old Harbour','Tides',NULL,'@MUSIC@/Old Harbour/Tides',NULL,1998,NULL,1,1,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,0),
(7,1,'@MUSIC@/夜の庭園/Stones/1 Moss.wav','Moss','夜の庭園',3,1,NULL,2000,8000,16,2,NULL,NULL,NULL,1,1798651119,'夜の庭園','Stones',NULL,'@MUSIC@/夜の庭園/Stones',NULL,2023,NULL,1,1,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,0),
(8,1,'@MUSIC@/夜の庭園/Stones/2 Lantern.wav','Lantern','夜の庭園',3,2,NULL,2000,8000,16,2,NULL,NULL,NULL,1,1798651119,'夜の庭園','Stones',NULL,'@MUSIC@/夜の庭園/Stones',NULL,2023,NULL,1,1,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,0),
(9,1,'@MUSIC@/夜の庭園/Stones/3 Rain.wav','Rain','夜の庭園',3,3,NULL,2000,8000,16,2,NULL,NULL,NULL,1,1798651119,'夜の庭園','Stones',NULL,'@MUSIC@/夜の庭園/Stones',NULL,2023,NULL,1,1,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,0);
INSERT INTO track_search(rowid,title,artist,album,genres) VALUES
(1,'Dew','Anna Bell','Morning Field','Folk'),
(2,'Gate','Anna Bell','Morning Field','Folk'),
(3,'Lark','Anna Bell','Morning Field','Folk'),
(4,'Ebb','Old Harbour','Tides','Folk'),
(5,'Flood','Old Harbour','Tides','Folk'),
(6,'Slack','Old Harbour','Tides','Folk'),
(7,'Moss','夜の庭園','Stones','Folk'),
(8,'Lantern','夜の庭園','Stones','Folk'),
(9,'Rain','夜の庭園','Stones','Folk');
CREATE INDEX scanned_root ON scanned_files(root_id);
CREATE INDEX scanned_inode ON scanned_files(inode) WHERE inode IS NOT NULL;
CREATE INDEX play_events_track ON play_events(track_id);
CREATE INDEX play_events_time ON play_events(started_at);
CREATE INDEX playlist_tracks_track ON playlist_tracks(track_id);
CREATE INDEX track_genres_genre ON track_genres(genre_id);
CREATE INDEX album_rollup_plays ON album_rollup(plays DESC);
CREATE INDEX album_rollup_last ON album_rollup(last_played DESC);
CREATE INDEX album_rollup_added ON album_rollup(added_at DESC);
CREATE INDEX album_rollup_present ON album_rollup(present_tracks);
CREATE INDEX track_rollup_plays ON track_rollup(plays DESC);
CREATE INDEX track_rollup_touched ON track_rollup(last_touched DESC);
CREATE TRIGGER track_rollup_play AFTER INSERT ON play_events
WHEN NEW.track_id IS NOT NULL
BEGIN
    INSERT INTO track_rollup (track_id, plays, last_played, last_touched)
    VALUES (
        NEW.track_id,
        CASE WHEN NEW.duration_ms = 0 OR NEW.played_ms * 2 >= NEW.duration_ms THEN 1 ELSE 0 END,
        CASE WHEN NEW.duration_ms = 0 OR NEW.played_ms * 2 >= NEW.duration_ms
             THEN NEW.started_at END,
        NEW.started_at
    )
    ON CONFLICT(track_id) DO UPDATE
      SET plays = plays + CASE WHEN NEW.duration_ms = 0
                                 OR NEW.played_ms * 2 >= NEW.duration_ms THEN 1 ELSE 0 END,
          last_played = CASE WHEN NEW.duration_ms = 0 OR NEW.played_ms * 2 >= NEW.duration_ms
                             THEN max(COALESCE(last_played, 0), NEW.started_at)
                             ELSE last_played END,
          last_touched = max(COALESCE(last_touched, 0), NEW.started_at);
END;
CREATE TRIGGER album_rollup_play AFTER INSERT ON play_events
WHEN NEW.track_id IS NOT NULL
 AND (NEW.duration_ms = 0 OR NEW.played_ms * 2 >= NEW.duration_ms)
BEGIN
    INSERT INTO album_rollup (album_id, plays, last_played)
    SELECT t.album_id, 1, NEW.started_at
    FROM tracks t WHERE t.id = NEW.track_id AND t.album_id IS NOT NULL
    ON CONFLICT(album_id) DO UPDATE
      SET plays = plays + 1,
          last_played = max(COALESCE(last_played, 0), NEW.started_at);
END;
CREATE INDEX track_rollup_top ON track_rollup(plays DESC, last_played DESC);
CREATE INDEX album_rollup_top ON album_rollup(plays DESC, last_played DESC);
CREATE INDEX track_rollup_last_played ON track_rollup(last_played DESC);
CREATE INDEX audio_features_bpm ON audio_features(bpm);
CREATE TRIGGER library_totals_play AFTER INSERT ON play_events
BEGIN
    UPDATE library_totals
       SET plays = plays + (CASE WHEN NEW.duration_ms = 0
                                   OR NEW.played_ms * 2 >= NEW.duration_ms
                                 THEN 1 ELSE 0 END),
           listened_ms = listened_ms + COALESCE(NEW.played_ms, 0),
           skips = skips + COALESCE(NEW.skipped, 0),
           bit_perfect = bit_perfect + COALESCE(NEW.bit_perfect, 0),
           tracks = tracks + (CASE WHEN NEW.track_id IS NOT NULL
                                    AND NOT EXISTS (SELECT 1 FROM play_events p
                                                     WHERE p.track_id = NEW.track_id
                                                       AND p.rowid <> NEW.rowid)
                                   THEN 1 ELSE 0 END),
           -- min() over a NULL is NULL, and the first play is the one that
           -- finds it NULL.
           since = COALESCE(min(since, NEW.started_at), NEW.started_at)
     WHERE id = 1;
END;
CREATE INDEX albums_title ON albums(title COLLATE NOCASE);
CREATE INDEX albums_artist_year_title
    ON albums(album_artist COLLATE NOCASE, year, title COLLATE NOCASE);
CREATE INDEX albums_year_title ON albums(year DESC, title COLLATE NOCASE);
CREATE TRIGGER track_search_genre_in AFTER INSERT ON track_genres
BEGIN
    UPDATE track_search
       SET genres = COALESCE((SELECT group_concat(g.name, ' ') FROM track_genres tg
                              JOIN genres g ON g.id = tg.genre_id
                              WHERE tg.track_id = NEW.track_id), '')
     WHERE rowid = NEW.track_id;
END;
CREATE TRIGGER track_search_genre_out AFTER DELETE ON track_genres
BEGIN
    UPDATE track_search
       SET genres = COALESCE((SELECT group_concat(g.name, ' ') FROM track_genres tg
                              JOIN genres g ON g.id = tg.genre_id
                              WHERE tg.track_id = OLD.track_id), '')
     WHERE rowid = OLD.track_id;
END;
CREATE INDEX scanned_files_container ON scanned_files(container) WHERE container IS NOT NULL;
CREATE INDEX playlist_folder_position ON playlists(folder_id, custom_position);
CREATE INDEX playlist_tracks_source ON playlist_tracks(source_id, external_id);
CREATE INDEX playlist_tags_name ON playlist_tags(tag);
CREATE UNIQUE INDEX albums_identity
    ON albums(title, album_artist, ifnull(mbid, ''), folder, version_key);
CREATE INDEX album_members_artist ON album_members(artist, album_id, track_id);
CREATE INDEX album_members_album ON album_members(album_id, artist, track_id);
CREATE INDEX album_artist_rollup_artist ON album_artist_rollup(artist, album_id);
CREATE TRIGGER album_artist_rollup_in AFTER INSERT ON album_members
BEGIN
    INSERT INTO album_artist_rollup(album_id, artist, tracks) VALUES (NEW.album_id, NEW.artist, 1)
    ON CONFLICT(album_id, artist) DO UPDATE SET tracks = tracks + 1;
END;
CREATE TRIGGER album_artist_rollup_out AFTER DELETE ON album_members
BEGIN
    UPDATE album_artist_rollup SET tracks = tracks - 1
    WHERE album_id = OLD.album_id AND artist = OLD.artist COLLATE NOCASE;
    DELETE FROM album_artist_rollup
    WHERE album_id = OLD.album_id AND artist = OLD.artist COLLATE NOCASE AND tracks <= 0;
END;
CREATE INDEX play_genres_genre ON play_genres(genre, event_id);
CREATE INDEX play_events_source_time ON play_events(source_id, started_at);
CREATE INDEX credit_parts_name ON credit_parts(name, credit);
CREATE TRIGGER album_members_album_changed AFTER UPDATE OF album_artist ON albums
BEGIN
    DELETE FROM album_members WHERE album_id = NEW.id;
    INSERT OR IGNORE INTO album_members
        SELECT t.album_id, t.id, p.name FROM tracks t JOIN albums a ON a.id = t.album_id JOIN credit_parts p ON p.credit = trim(a.album_artist)
        WHERE t.album_id = NEW.id AND t.present = 1
        UNION
        SELECT t.album_id, t.id, trim(a.album_artist) FROM tracks t JOIN albums a ON a.id = t.album_id
        WHERE t.album_id = NEW.id AND t.present = 1 AND trim(a.album_artist) <> ''
          AND NOT EXISTS (SELECT 1 FROM credit_parts WHERE credit = trim(a.album_artist))
        UNION
        SELECT t.album_id, t.id, p.name FROM tracks t JOIN albums a ON a.id = t.album_id JOIN credit_parts p ON p.credit = trim(t.artist)
        WHERE t.album_id = NEW.id AND t.present = 1
        UNION
        SELECT t.album_id, t.id, trim(t.artist) FROM tracks t JOIN albums a ON a.id = t.album_id
        WHERE t.album_id = NEW.id AND t.present = 1 AND trim(t.artist) <> ''
          AND NOT EXISTS (SELECT 1 FROM credit_parts WHERE credit = trim(t.artist))
        UNION
        SELECT t.album_id, t.id, p.name FROM tracks t JOIN albums a ON a.id = t.album_id JOIN credit_parts p ON p.credit = trim(t.album_credit)
        WHERE t.album_id = NEW.id AND t.present = 1
        UNION
        SELECT t.album_id, t.id, trim(t.album_credit) FROM tracks t JOIN albums a ON a.id = t.album_id
        WHERE t.album_id = NEW.id AND t.present = 1 AND trim(t.album_credit) <> ''
          AND NOT EXISTS (SELECT 1 FROM credit_parts WHERE credit = trim(t.album_credit));
END;
CREATE INDEX track_composers_composer ON track_composers(composer_id);
CREATE INDEX playlists_last_played ON playlists(last_played_at DESC);
CREATE INDEX mood_features_analyzer ON mood_features(analyzer, version);
CREATE INDEX analysis_results_track ON analysis_results(track_id, run_id);
CREATE TRIGGER version_catalog_albums_insert AFTER INSERT ON albums
BEGIN UPDATE version_catalog_revision SET revision = revision + 1 WHERE id = 1; END;
CREATE TRIGGER version_catalog_albums_delete AFTER DELETE ON albums
BEGIN UPDATE version_catalog_revision SET revision = revision + 1 WHERE id = 1; END;
CREATE TRIGGER version_catalog_albums_update AFTER UPDATE OF id, title, album_artist, folder ON albums
WHEN old.id IS NOT new.id OR old.title IS NOT new.title OR old.album_artist IS NOT new.album_artist OR old.folder IS NOT new.folder
BEGIN UPDATE version_catalog_revision SET revision = revision + 1 WHERE id = 1; END;
CREATE TRIGGER version_catalog_sources_insert AFTER INSERT ON sources
BEGIN UPDATE version_catalog_revision SET revision = revision + 1 WHERE id = 1; END;
CREATE TRIGGER version_catalog_sources_delete AFTER DELETE ON sources
BEGIN UPDATE version_catalog_revision SET revision = revision + 1 WHERE id = 1; END;
CREATE TRIGGER version_catalog_sources_update AFTER UPDATE OF id, provider, instance, enabled, label, icon, kind ON sources
WHEN old.id IS NOT new.id OR old.provider IS NOT new.provider OR old.instance IS NOT new.instance OR old.enabled IS NOT new.enabled OR old.label IS NOT new.label OR old.icon IS NOT new.icon OR old.kind IS NOT new.kind
BEGIN UPDATE version_catalog_revision SET revision = revision + 1 WHERE id = 1; END;
CREATE TRIGGER version_catalog_album_preferences_insert AFTER INSERT ON album_preferences
BEGIN UPDATE version_catalog_revision SET revision = revision + 1 WHERE id = 1; END;
CREATE TRIGGER version_catalog_album_preferences_delete AFTER DELETE ON album_preferences
BEGIN UPDATE version_catalog_revision SET revision = revision + 1 WHERE id = 1; END;
CREATE TRIGGER version_catalog_album_preferences_update AFTER UPDATE OF group_key, album_id ON album_preferences
WHEN old.group_key IS NOT new.group_key OR old.album_id IS NOT new.album_id
BEGIN UPDATE version_catalog_revision SET revision = revision + 1 WHERE id = 1; END;
CREATE TRIGGER version_catalog_album_artist_rollup_insert AFTER INSERT ON album_artist_rollup
BEGIN UPDATE version_catalog_revision SET revision = revision + 1 WHERE id = 1; END;
CREATE TRIGGER version_catalog_album_artist_rollup_delete AFTER DELETE ON album_artist_rollup
BEGIN UPDATE version_catalog_revision SET revision = revision + 1 WHERE id = 1; END;
CREATE TRIGGER version_catalog_album_artist_rollup_update AFTER UPDATE OF album_id, artist, tracks ON album_artist_rollup
WHEN old.album_id IS NOT new.album_id OR old.artist IS NOT new.artist OR old.tracks IS NOT new.tracks
BEGIN UPDATE version_catalog_revision SET revision = revision + 1 WHERE id = 1; END;
CREATE INDEX metadata_cache_age ON metadata_cache(fetched_at, key);
CREATE INDEX metadata_contributor ON metadata_contributions(contributor_id);
CREATE INDEX metadata_role ON metadata_contributions(role, contributor_id);
CREATE TRIGGER playlist_sync_key_insert AFTER INSERT ON playlists BEGIN
    INSERT INTO playlist_sync_keys(playlist_id,key) VALUES (new.id,lower(hex(randomblob(16))));
END;
CREATE INDEX offline_audio_entry ON offline_audio(source_id, account, identity, entry, state);
CREATE INDEX rating_outbox_due ON rating_outbox(next_at);
CREATE INDEX favorite_outbox_due ON favorite_outbox(next_at);
CREATE INDEX local_release_group ON local_release_members(group_key,track_id);
CREATE TRIGGER version_catalog_local_presentation_update AFTER UPDATE OF version_key ON albums
WHEN old.version_key IS NOT new.version_key
BEGIN UPDATE version_catalog_revision SET revision = revision + 1 WHERE id = 1; END;
CREATE INDEX tracks_album ON tracks(album_id);
CREATE INDEX tracks_artist ON tracks(artist);
CREATE INDEX tracks_present ON tracks(present);
CREATE INDEX tracks_isrc ON tracks(isrc) WHERE isrc IS NOT NULL;
CREATE INDEX tracks_mbid ON tracks(recording_mbid) WHERE recording_mbid IS NOT NULL;
CREATE INDEX tracks_album_present ON tracks(album_id, present);
CREATE INDEX tracks_present_added ON tracks(present, added_at);
CREATE INDEX tracks_present_duration ON tracks(present, duration_ms);
CREATE INDEX tracks_release_part ON tracks(source_id, release_part);
CREATE INDEX tracks_source_generation ON tracks(source_id, sync_generation);
CREATE INDEX tracks_label ON tracks(label COLLATE NOCASE) WHERE label IS NOT NULL;
CREATE INDEX tracks_present_source_album ON tracks(present, source_id, album_id);
CREATE TRIGGER album_rollup_track_in AFTER INSERT ON tracks
WHEN NEW.album_id IS NOT NULL
BEGIN
    INSERT INTO album_rollup (album_id, added_at, present_tracks)
    VALUES (NEW.album_id, NEW.added_at, CASE WHEN NEW.present = 1 THEN 1 ELSE 0 END)
    ON CONFLICT(album_id) DO UPDATE
      SET added_at = max(added_at, NEW.added_at),
          present_tracks = present_tracks + CASE WHEN NEW.present = 1 THEN 1 ELSE 0 END;
END;
CREATE TRIGGER album_rollup_track_out AFTER DELETE ON tracks
WHEN OLD.album_id IS NOT NULL AND OLD.present = 1
BEGIN
    UPDATE album_rollup SET present_tracks = max(0, present_tracks - 1)
     WHERE album_id = OLD.album_id;
END;
CREATE TRIGGER album_rollup_track_moved AFTER UPDATE OF album_id, added_at, present ON tracks
BEGIN
    INSERT INTO album_rollup (album_id, added_at)
    SELECT NEW.album_id, NEW.added_at WHERE NEW.album_id IS NOT NULL
    ON CONFLICT(album_id) DO UPDATE SET added_at = max(added_at, NEW.added_at);
    UPDATE album_rollup
       SET present_tracks = (SELECT count(*) FROM tracks t
                             WHERE t.album_id = album_rollup.album_id AND t.present = 1)
     WHERE album_id IN (OLD.album_id, NEW.album_id);
END;
CREATE TRIGGER track_search_in AFTER INSERT ON tracks
BEGIN
    INSERT INTO track_search (rowid, title, artist, album, genres)
    VALUES (
        NEW.id,
        NEW.title,
        NEW.artist,
        COALESCE((SELECT a.title FROM albums a WHERE a.id = NEW.album_id), ''),
        ''
    );
END;
CREATE TRIGGER track_search_out AFTER DELETE ON tracks
BEGIN
    DELETE FROM track_search WHERE rowid = OLD.id;
END;
CREATE TRIGGER track_search_changed AFTER UPDATE OF title, artist, album_id ON tracks
BEGIN
    DELETE FROM track_search WHERE rowid = NEW.id;
    INSERT INTO track_search (rowid, title, artist, album, genres)
    VALUES (
        NEW.id,
        NEW.title,
        NEW.artist,
        COALESCE((SELECT a.title FROM albums a WHERE a.id = NEW.album_id), ''),
        COALESCE((SELECT group_concat(g.name, ' ') FROM track_genres tg
                  JOIN genres g ON g.id = tg.genre_id
                  WHERE tg.track_id = NEW.id), '')
    );
END;
CREATE TRIGGER album_members_track_out AFTER DELETE ON tracks
BEGIN
    DELETE FROM album_members WHERE track_id = OLD.id;
END;
CREATE TRIGGER album_members_track_in AFTER INSERT ON tracks
WHEN NEW.present = 1 AND NEW.album_id IS NOT NULL
BEGIN
    INSERT OR IGNORE INTO album_members
        SELECT t.album_id, t.id, p.name FROM tracks t JOIN albums a ON a.id = t.album_id JOIN credit_parts p ON p.credit = trim(a.album_artist)
        WHERE t.id = NEW.id
        UNION
        SELECT t.album_id, t.id, trim(a.album_artist) FROM tracks t JOIN albums a ON a.id = t.album_id
        WHERE t.id = NEW.id AND trim(a.album_artist) <> ''
          AND NOT EXISTS (SELECT 1 FROM credit_parts WHERE credit = trim(a.album_artist))
        UNION
        SELECT t.album_id, t.id, p.name FROM tracks t JOIN albums a ON a.id = t.album_id JOIN credit_parts p ON p.credit = trim(t.artist)
        WHERE t.id = NEW.id
        UNION
        SELECT t.album_id, t.id, trim(t.artist) FROM tracks t JOIN albums a ON a.id = t.album_id
        WHERE t.id = NEW.id AND trim(t.artist) <> ''
          AND NOT EXISTS (SELECT 1 FROM credit_parts WHERE credit = trim(t.artist))
        UNION
        SELECT t.album_id, t.id, p.name FROM tracks t JOIN albums a ON a.id = t.album_id JOIN credit_parts p ON p.credit = trim(t.album_credit)
        WHERE t.id = NEW.id
        UNION
        SELECT t.album_id, t.id, trim(t.album_credit) FROM tracks t JOIN albums a ON a.id = t.album_id
        WHERE t.id = NEW.id AND trim(t.album_credit) <> ''
          AND NOT EXISTS (SELECT 1 FROM credit_parts WHERE credit = trim(t.album_credit));
END;
CREATE TRIGGER album_members_track_changed
AFTER UPDATE OF album_id, present, artist, album_credit ON tracks
BEGIN
    DELETE FROM album_members WHERE track_id = NEW.id;
    INSERT OR IGNORE INTO album_members
        SELECT t.album_id, t.id, p.name FROM tracks t JOIN albums a ON a.id = t.album_id JOIN credit_parts p ON p.credit = trim(a.album_artist)
        WHERE t.id = NEW.id AND t.present = 1
        UNION
        SELECT t.album_id, t.id, trim(a.album_artist) FROM tracks t JOIN albums a ON a.id = t.album_id
        WHERE t.id = NEW.id AND t.present = 1 AND trim(a.album_artist) <> ''
          AND NOT EXISTS (SELECT 1 FROM credit_parts WHERE credit = trim(a.album_artist))
        UNION
        SELECT t.album_id, t.id, p.name FROM tracks t JOIN albums a ON a.id = t.album_id JOIN credit_parts p ON p.credit = trim(t.artist)
        WHERE t.id = NEW.id AND t.present = 1
        UNION
        SELECT t.album_id, t.id, trim(t.artist) FROM tracks t JOIN albums a ON a.id = t.album_id
        WHERE t.id = NEW.id AND t.present = 1 AND trim(t.artist) <> ''
          AND NOT EXISTS (SELECT 1 FROM credit_parts WHERE credit = trim(t.artist))
        UNION
        SELECT t.album_id, t.id, p.name FROM tracks t JOIN albums a ON a.id = t.album_id JOIN credit_parts p ON p.credit = trim(t.album_credit)
        WHERE t.id = NEW.id AND t.present = 1
        UNION
        SELECT t.album_id, t.id, trim(t.album_credit) FROM tracks t JOIN albums a ON a.id = t.album_id
        WHERE t.id = NEW.id AND t.present = 1 AND trim(t.album_credit) <> ''
          AND NOT EXISTS (SELECT 1 FROM credit_parts WHERE credit = trim(t.album_credit));
END;
CREATE TRIGGER version_catalog_tracks_insert AFTER INSERT ON tracks
BEGIN UPDATE version_catalog_revision SET revision = revision + 1 WHERE id = 1; END;
CREATE TRIGGER version_catalog_tracks_delete AFTER DELETE ON tracks
BEGIN UPDATE version_catalog_revision SET revision = revision + 1 WHERE id = 1; END;
CREATE TRIGGER version_catalog_tracks_update AFTER UPDATE OF id, album_id, source_id, external_id, duration_ms, bit_depth, sample_rate_hz, present, reachable, codec ON tracks
WHEN old.id IS NOT new.id OR old.album_id IS NOT new.album_id OR old.source_id IS NOT new.source_id OR old.external_id IS NOT new.external_id OR old.duration_ms IS NOT new.duration_ms OR old.bit_depth IS NOT new.bit_depth OR old.sample_rate_hz IS NOT new.sample_rate_hz OR old.present IS NOT new.present OR old.reachable IS NOT new.reachable OR old.codec IS NOT new.codec
BEGIN UPDATE version_catalog_revision SET revision = revision + 1 WHERE id = 1; END;
CREATE TRIGGER version_catalog_tracks_advisory_update AFTER UPDATE OF explicit ON tracks
WHEN old.explicit IS NOT new.explicit
BEGIN UPDATE version_catalog_revision SET revision = revision + 1 WHERE id = 1; END;
CREATE UNIQUE INDEX tags_name ON tags(name COLLATE NOCASE) WHERE word_key IS NULL;
CREATE INDEX track_tags_track ON track_tags(track_id, tag_id);
CREATE INDEX album_tags_album ON album_tags(album_id, tag_id);
CREATE INDEX source_tags_item ON source_tags(source, kind, external_id);
DELETE FROM sqlite_sequence;
INSERT INTO sqlite_sequence(name,seq) VALUES('tracks',9);
ANALYZE;
PRAGMA user_version = 60;
COMMIT;
