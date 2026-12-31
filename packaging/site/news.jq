# The lines "what is new" of the front page, from the text of a release: three to five <li>.
# The text has a part "## What is new" or "## What changed" with groups: a bold line, then "- " lines. Each group
# gives its first line; with fewer than three groups the next lines fill up. Of a line the first sentence is
# taken (without the group's name when it begins with it), links lose their address, and everything is escaped before `code` gets its tag.
def plain:
  gsub("[\\p{C}]"; "")
  | gsub("\\s*\\((?:part of )?\\[#[0-9]+\\]\\([^)]*\\)(?:, \\[#[0-9]+\\]\\([^)]*\\))*\\)"; "")
  | gsub("\\[(?<t>[^\\]]*)\\]\\([^)]*\\)"; .t) | gsub("\\*\\*"; "");
def first_sentence: sub("(?<a>[^.;]*(?:[.;][^\\s][^.;]*)*)[.;]\\s.*$"; .a) | sub("[.;:]?\\s*$"; ".");
def short: if length > 220 then .[:220] | sub("\\s+\\S*$"; "") + "…" else . end;
def html: @html | gsub("`(?<c>[^`]+)`"; "<code>" + .c + "</code>") | gsub("`"; "");
reduce ((.body // "") | gsub("\r"; "") | split("\n")[]) as $l ({on: false, head: "", group: 0, rank: 0, out: []};
    if $l | test("^## ") then .on = ($l | test("^## what( is|'s|’s)? (new|changed)\\s*$"; "i"))
    elif .on | not then .
    elif $l | test("^\\*\\*[^*]+\\*\\*") then .head = ($l | capture("^\\*\\*(?<h>[^*]+)\\*\\*").h) | .group += 1 | .rank = 0
    elif $l | test("^- ") then
        .out += [{head, group, rank, order: (.out | length), text: ($l[2:] | plain | first_sentence | short)}] | .rank += 1
    else . end)
| .out
| (map(.group) | unique | length) as $groups
| sort_by([.rank, .order])[:([3, ([5, $groups] | min)] | max)] | sort_by(.order)[]
| "<li>" + (.head as $h | if $h == "" or $h == "And" or (.text | startswith($h)) then "" else "<strong>" + (.head | plain | short | html) + ":</strong> " end) + (.text | html) + "</li>"
