#!/bin/sh
# Sourced by appimage.sh and private.sh in the AlmaLinux 9 container: builds SQLite (pinned and checked by sha256 in
# appimage/tools.lock) into $SQLITE_DEST/libsqlite3.so.0. Needs $w (a work folder) and the lock file read.
get() { curl -fsSL -o "$2" "$1"; echo "$3  $2" | sha256sum -c -; }
get "$SQLITE_URL" $w/sqlite.tar.gz "$SQLITE_SHA256"
tar -xzf $w/sqlite.tar.gz -C $w; mkdir -p $SQLITE_DEST
# The options of Fedora's sqlite, which the program's crate expects (column metadata, unlock notify, session, preupdate hook, FTS, R-tree, math functions).
gcc -O2 -fPIC -shared -Wl,-soname,libsqlite3.so.0 -o $SQLITE_DEST/libsqlite3.so.0 $w/sqlite-autoconf-*/sqlite3.c -lm -ldl -lpthread \
    -DSQLITE_ENABLE_COLUMN_METADATA -DSQLITE_ENABLE_DBSTAT_VTAB -DSQLITE_ENABLE_FTS3 -DSQLITE_ENABLE_FTS3_PARENTHESIS -DSQLITE_ENABLE_FTS4 -DSQLITE_ENABLE_FTS5 -DSQLITE_ENABLE_RTREE -DSQLITE_ENABLE_UNLOCK_NOTIFY -DSQLITE_ENABLE_STAT4 -DSQLITE_ENABLE_PREUPDATE_HOOK -DSQLITE_ENABLE_SESSION -DSQLITE_ENABLE_MATH_FUNCTIONS -DSQLITE_SECURE_DELETE -DSQLITE_USE_URI -DSQLITE_THREADSAFE=1
strip --strip-unneeded $SQLITE_DEST/libsqlite3.so.0
# Every sqlite3 function the program calls must be in it.
LD_LIBRARY_PATH=$SQLITE_DEST ldd -r /out/old/chiltuipa 2>&1 | grep "undefined symbol: sqlite3" && { echo "FAIL: the SQLite built here lacks a function"; exit 1; }
true
