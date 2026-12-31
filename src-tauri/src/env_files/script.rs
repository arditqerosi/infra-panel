//! What runs on the machine that has the files. Names, states and places are found out there, so
//! that no value leaves it. A value goes in through standard input, and comes out only in `show`.
//!
//! Each line of an answer starts with `::`; what else a login shell prints is ignored. The last one
//! is `::done`: without it the connection ended before the script did.

use crate::ssh::shell_quote;

/// Shell: `kind`, `mark` and `in_git` say what is known of a file in the current folder. `stop` reads
/// a value that is on its way (`part` is set then) to its end, so that sending it does not fail.
/// Git before 2.26 also says "ignored" for a rule that starts with `!`, so `in_git` reads the rule.
const COMMON: &str = r#"unset CDPATH; LC_ALL=C; export LC_ALL; umask 077
say() { printf '::%s\n' "$*"; }
stop() { if [ -n "${part:-}" ]; then cat >/dev/null; fi; say "stop $1"; say 'done'; exit 0; }
inside() { case "$(pwd -P)/" in "$root"/*) return 0 ;; esac; return 1; }
kind() {
  if [ -L "./$1" ]; then echo link
  elif [ ! -e "./$1" ]; then echo none
  elif [ ! -f "./$1" ] || [ ! -r "./$1" ]; then echo unreadable
  elif [ "$(tr -d '\000' < "./$1" | wc -c)" -ne "$(wc -c < "./$1")" ]; then echo unreadable
  else echo file; fi
}
mark() {
  if [ ! -e "./$1" ] && [ ! -L "./$1" ]; then echo none
  elif stat -c %i . >/dev/null 2>&1; then stat -c '%s.%y.%z.%i' "./$1" 2>/dev/null | tr -c 'A-Za-z0-9.\n' _
  else stat -f '%z.%Fm.%Fc.%i' "./$1" 2>/dev/null | tr -c 'A-Za-z0-9.\n' _; fi
}
in_git() {
  [ "$(git rev-parse --is-inside-work-tree 2>/dev/null </dev/null)" = true ] || { echo unknown; return; }
  tracked=$(git ls-files -- "./$1" 2>/dev/null </dev/null) || { echo unknown; return; }
  [ -z "$tracked" ] || { echo tracked; return; }
  rule=$(git check-ignore -v -- "./$1" 2>/dev/null </dev/null)
  case $? in 0) ;; 1) echo open; return ;; *) echo unknown; return ;; esac
  case "$rule" in *:[0-9]*:!*) echo open ;; *) echo ignored ;; esac
}
cd -- "$repo" 2>/dev/null || stop repository
root=$(pwd -P)
from=
if [ -n "$templates" ] && (cd -- "./$templates" 2>/dev/null && inside); then from=$root/$templates; fi
template() { if [ -n "$from" ] && [ -f "$from/$1.example" ] && [ ! -L "$from/$1.example" ]; then printf '%s\n' "$from/$1.example"; fi; }
"#;

const ENTER: &str = r#"[ -e "./$folder" ] || stop folder
cd -- "./$folder" 2>/dev/null || stop closed
inside || stop outside
"#;

/// awk: `parse` reads a line like `kubectl --from-env-file` and kustomize do. 1 = `key` and `val`,
/// 0 = a comment or an empty line, -1 = a line that they refuse or fill from somewhere else.
const PARSE: &str = r##"
function parse(line,   at) {
  if (index(line, "\357\273\277") == 1) line = substr(line, length("\357\273\277") + 1)
  cr = sub(/\r$/, "", line) ? "\r" : ""
  sub(/^[ \t\r\f\v]+/, "", line)
  if (line == "" || index(line, "#") == 1) return 0
  at = index(line, "=")
  if (at == 0) return -1
  key = substr(line, 1, at - 1); val = substr(line, at + 1)
  return key ~ /^[A-Za-z_.-][A-Za-z0-9_.-]*$/ ? 1 : -1
}
"##;

/// A name that only the file has, right after a line that is not `NAME=value`, can be the end of a
/// pasted key: it is counted, not shown.
const LIST: &str = r#"
BEGIN {
  file = ENVIRON["F"]; example = ENVIRON["T"]; odd = 0
  if (example != "") while ((getline line < example) > 0) if (parse(line) > 0 && !(key in wanted)) { asked[++m] = key; wanted[key] = val }
  if (file != "") {
    while ((r = (getline line < file)) > 0) {
      p = parse(line)
      if (p < 0 || (p > 0 && after && !(key in wanted) && !(key in seen))) { odd++; after = 1 }
      else if (p > 0) { if (!(key in seen)) here[++n] = key; seen[key]++; value[key] = val; after = 0 }
    }
    if (r < 0) { print "::unread"; exit }
  }
  for (i = 1; i <= m; i++) {
    key = asked[i]
    if (!(key in seen)) { state = "missing"; seen[key] = 0 }
    else if (value[key] == "") state = "empty"
    else state = (value[key] "" == wanted[key] "") ? "same" : "set"
    print "::name " state " " (wanted[key] == "" ? "blank" : "filled") " " (seen[key] > 1 ? "twice" : "once") " " key
  }
  for (i = 1; i <= n; i++) if (!(here[i] in wanted))
    print "::name " (value[here[i]] == "" ? "empty" : "set") " unknown " (seen[here[i]] > 1 ? "twice" : "once") " " here[i]
  if (odd) print "::odd " odd
}
"#;

const LIST_FILES: &str = r#"have=1
if [ ! -e "./$folder" ]; then have=0; say 'folder missing'
else cd -- "./$folder" 2>/dev/null || stop closed; inside || stop outside; fi
[ -z "$templates" ] || [ -n "$from" ] || say 'templates missing'
if [ -n "$create" ] && [ -f "$root/$create" ]; then 
  first=; IFS= read -r first < "$root/$create"
  if [ -x "$root/$create" ]; then say 'create run'; else case "$first" in '#!'*bash*) say 'create bash' ;; *) say 'create read' ;; esac; fi
fi
{
  if [ $have = 1 ]; then for f in .env .*.env *.env; do if [ -e "./$f" ] || [ -L "./$f" ]; then printf '%s\n' "$f" | tr -c 'A-Za-z0-9._\n-' '?' ; fi; done; fi
  if [ -n "$from" ]; then for f in "$from"/.env.example "$from"/.*.env.example "$from"/*.env.example; do
    if [ -f "$f" ] && [ ! -L "$f" ]; then f=${f##*/}; printf '%s\n' "${f%.example}" | tr -c 'A-Za-z0-9._\n-' '?'; fi
  done; fi
} | sort -u | while IFS= read -r f; do
  case "$f" in .deployment-app-*) continue ;; *\?*) say skipped; continue ;; *.env) ;; *) continue ;; esac
  k=none; m=none; g=unknown
  if [ $have = 1 ]; then k=$(kind "$f"); m=$(mark "$f"); g=$(in_git "$f"); fi
  t=$(template "$f"); r=; if [ "$k" = file ]; then r=./$f; fi
  if [ -n "$t" ]; then e=template; else e=alone; fi
  say "file $k $g $e ${m:-unknown} $f"
  if [ "$k" = file ] || [ "$k" = none ]; then F=$r T=$t awk "$list" </dev/null; fi
done
"#;

const SHOW: &str = r#"
BEGIN {
  file = ENVIRON["F"]; name = ENVIRON["N"]
  while ((r = (getline line < file)) > 0) if (parse(line) > 0 && key == name) { found++; value = val }
  if (r < 0) print "::stop unreadable"
  else if (!found) print "::stop gone"
  else if (found > 1) print "::stop twice"
  else print "::value " value
}
"#;

const SHOW_VALUE: &str = r#"k=$(kind "$file"); [ "$k" = file ] || stop "$k"
F=./$file N=$name awk "$show" </dev/null || stop unreadable
"#;

const PLACES: &str = r#"
BEGIN {
  file = ENVIRON["F"]; name = ENVIRON["N"]; other = ENVIRON["O"]
  while ((getline line < file) > 0) if (parse(line) > 0 && key == name) old = val
  close(file)
  if (old == "") exit
  while ((r = (getline line < other)) > 0) {
    p = parse(line)
    if (p < 0) after = 1
    if (p > 0 && !(other == file && key == name) && index(val, old)) { if (after) hidden = 1; else print "::place " substr(other, 3) " " key }
  }
  if (r < 0 || hidden) print "::unread " substr(other, 3)
}
"#;

const FIND_PLACES: &str = r#"k=$(kind "$file"); [ "$k" = file ] || stop "$k"
for o in .env .*.env *.env; do
  case "$o" in .deployment-app-*) continue ;; esac
  k=$(kind "$o"); [ "$k" != none ] || continue
  case "$o" in *[!A-Za-z0-9._-]*) say skipped; continue ;; esac
  if [ "$k" = file ]; then F=./$file N=$name O=./$o awk "$places" </dev/null || say "unread $o"; else say "unread $o"; fi
done
"#;

/// Reads the value and then the line `end`, so half a value is never written. The new file is read
/// back and compared: a full disk is not always an error of `print`.
const WRITE: &str = r#"
BEGIN {
  file = ENVIRON["F"]; example = ENVIRON["T"]; part = ENVIRON["P"]; name = ENVIRON["N"]
  if ((getline value) <= 0 || (getline last) <= 0 || last != "end") exit 10
  if (file != "") {
    while ((r = (getline line < file)) > 0) {
      out[++n] = line
      if (parse(line) > 0) { ending = cr; if (key == name) { at = n; found++; old = val } }
    }
    if (r < 0) exit 14
  }
  if (found > 1) exit 11
  if (old != "" && ENVIRON["R"] != "replace") exit 12
  if (!found) {
    if (example != "") while ((getline line < example) > 0) if (parse(line) > 0 && key == name) known = 1
    if (!known) exit 13
    out[++n] = name "=" value ending
  } else {
    parse(out[at])
    out[at] = substr(out[at], 1, index(out[at], name "=") - 1) name "=" value cr
  }
  for (i = 1; i <= n; i++) print out[i] > part
  close(part)
  for (i = 1; (r = (getline line < part)) > 0; i++) if (i > n || line "" != out[i] "") exit 14
  if (r < 0 || i != n + 1) exit 14
}
"#;

const PUT_VALUE: &str = r#"k=$(kind "$file"); case "$k" in file | none) ;; *) stop "$k" ;; esac
t=$(template "$file")
[ "$k" = file ] || [ -n "$t" ] || stop gone
[ "$(mark "$file")" = "$seen" ] || stop changed
g=$(in_git "$file"); [ "$g" = ignored ] || stop "$g"
g=$(in_git "$part"); [ "$g" = ignored ] || stop open
me=$(id -u); o=$file; if [ "$k" = none ]; then o=.; fi
owner=$(stat -c '%u:%g' "./$o" 2>/dev/null || stat -f '%u:%g' "./$o" 2>/dev/null)
[ -n "$owner" ] || stop write
if [ "$k" = file ] && [ "$me" != 0 ] && [ "$me" != "${owner%%:*}" ]; then stop owner; fi
find . -maxdepth 1 -type f -name '.deployment-app-*.env' -mmin +10 -exec rm -f {} \; >/dev/null 2>&1 </dev/null
if [ -e "./$part" ] || [ -L "./$part" ]; then stop write; fi
trap 'rm -f "./$part"' EXIT
trap 'exit 129' HUP; trap 'exit 130' INT; trap 'exit 141' PIPE; trap 'exit 143' TERM
r=; if [ "$k" = file ]; then r=./$file; fi
F=$r T=$t P=./$part N=$name R=$replace awk "$write" 2>/dev/null
case $? in 0) ;; 10) stop cut ;; 11) stop twice ;; 12) stop filled ;; 13) stop gone ;; *) stop write ;; esac
chmod 600 "./$part" 2>/dev/null || stop write
if [ "$me" = 0 ]; then chown "$owner" "./$part" 2>/dev/null || stop write; fi
[ "$(mark "$file")" = "$seen" ] || stop changed
mv -f "./$part" "./$file" 2>/dev/null </dev/null || stop write
say saved
"#;

/// Where the files are. `repo` is quoted already, the way `Executor::path` does it.
pub struct Place<'a> {
    pub repo: String,
    pub folder: &'a str,
    pub templates: &'a str,
}

fn script(place: &Place, more: &[(&str, &str)], body: &[&str]) -> String {
    let known = [("folder", place.folder), ("templates", place.templates)];
    let set: String = known.iter().chain(more).map(|(name, value)| format!("{name}={}\n", shell_quote(value))).collect();
    format!("sh -c {}", shell_quote(&format!("repo={}\n{set}{COMMON}{}say 'done'", place.repo, body.concat())))
}

fn awk(program: &str) -> String {
    format!("{PARSE}{program}")
}

pub fn list(place: &Place, create: &str) -> String {
    script(place, &[("create", create), ("list", &awk(LIST))], &[LIST_FILES])
}

pub fn show(place: &Place, file: &str, name: &str) -> String {
    script(place, &[("file", file), ("name", name), ("show", &awk(SHOW))], &[ENTER, SHOW_VALUE])
}

pub fn places(place: &Place, file: &str, name: &str) -> String {
    script(place, &[("file", file), ("name", name), ("places", &awk(PLACES))], &[ENTER, FIND_PLACES])
}

/// `part` is the name of the new file until it replaces the old one.
pub fn put(place: &Place, file: &str, name: &str, seen: &str, replace: bool, part: &str) -> String {
    let replace = if replace { "replace" } else { "" };
    let values = [("file", file), ("name", name), ("seen", seen), ("replace", replace), ("part", part), ("write", &awk(WRITE))];
    script(place, &values, &[ENTER, PUT_VALUE])
}
