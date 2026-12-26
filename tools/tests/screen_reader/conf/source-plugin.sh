#!/usr/bin/bash
# A source that answers every search with one album and two songs (session.sh fills in the names).
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
  case "$(printf '%s' "$line" | sed -E 's/.*"method":"([^"]*)".*/\1/')" in
    initialize) result='{"protocol":1,"capabilities":{"search":true,"pages":true,"audio":true},"name":"@NAME@"}' ;;
    search) result='{"tracks":[{"kind":"track","ref":"track:one","title":"@TITLE@ Song","artist":"The Fixtures","album":"Early Hours","duration_ms":30000}],"albums":[{"kind":"album","ref":"album:one","title":"@TITLE@ Album","artist":"The Fixtures"}],"playlists":[]}' ;;
    *) result='{}' ;;
  esac
  printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$result"
done
