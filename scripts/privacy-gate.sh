#!/usr/bin/env bash
# Local privacy gate: fail when the tree contains personal identifiers or secrets.
#
# Usage: scripts/privacy-gate.sh [--root DIR] [--staged] [--binaries all|personal]
#
# Scans every file git would version (tracked, plus untracked and not ignored)
# under DIR, which defaults to the repository root. With --staged it scans what
# the next commit would contain instead: the staged blob of every staged path,
# whatever the working copy says now (the pre-commit hook runs this mode). Cargo.lock
# is skipped. A file with NUL bytes is scanned as it is, bytes and all, so neither a
# binary nor a text file with a stray NUL passes unread, and a second time with the NULs
# taken out, because text with a NUL after every character (UTF-16, what PowerShell writes)
# hides every pattern from a bytewise search; the line numbers are the file's. A symlink
# is not followed: its target text (what `readlink` prints) is scanned and reported as
# line 1 of the link. The name of every scanned path is matched too, submodules included,
# and a finding in a name is reported as `path:name: pattern-id`. Wherever a path is
# printed, the text any pattern matched in it is replaced by `***`, so a private match is
# not echoed through a file name. Prints one `path:line: pattern-id` per finding on stdout. Exit 0: clean. Exit 1: findings. Exit 2: the gate could not run.
# A grep warning about a pattern is printed on stderr as `<pattern-id> warning` and
# does not change the exit code.
#
# Executables (--binaries personal): by default a binary is scanned like any file, bytes and
# all, and a compiled executable then reports what compiled and compressed data holds by chance
# (a short private pattern in the bytes of an embedded, compressed front end) and what third-party
# code and the detector tables of our own code spell out (a contact address in a vendored
# assembler tag, a secret prefix next to a neighbouring string). With `--binaries personal` a
# regular file that starts with the ELF magic number is read as its printable strings instead
# (runs of 8 or more bytes in 0x20-0x7e; one leak is a string, and chance almost never makes a
# string of that length), and only for what is personal to a person: home paths, the private
# patterns and a private key header, each reported as `path:@OFFSET: pattern-id` with the byte
# offset of the string that holds it. The e-mail and the token shapes are not a finding in an
# executable, and neither silently: `privacy-gate: note:` lines on stderr count them per file.
# Every other file, text or binary, is scanned exactly as before, so the private pattern file
# must name the owner's address, handles and hostnames for an executable to be checked for them.
# Limits of the mode: a string stored as UTF-16 in an executable is not read, and compressed data
# inside an executable (an embedded front end) is opaque to every pattern, so scan its source
# form as text (docs/development.md, "Building a Linux release package").
#
# Public patterns (always on):
#   email      e-mail addresses, except noreply@anthropic.com, addresses at
#              users.noreply.github.com and RFC 2606 example domains (domain
#              names ignore case), the `git` account of a public forge or example
#              host with a repository (git@github.com:o/r.git,
#              ssh://git@github.com/o/r.git) and image names with a density
#              suffix (icon@2x.png). A self-hosted forge, a bare git@host and any
#              other address with a TLD are found. THIRD-PARTY-NOTICES.txt (at any
#              depth) is not read for addresses: it quotes the copyright lines of
#              third-party licences, which name their authors; every other pattern
#              reads it.
#   home-path  /home/<name> (case-sensitive) at the end of an absolute path or URL
#              path, however deep (file:///home/me, /mnt/backup/home/me); a relative
#              path such as src/home/lib.rs is a directory, not a home. And
#              C:\Users\<name> (either slash, any case). Except the placeholder
#              names me, someone and user.
#   secret     GitHub, Hugging Face, sk- (OpenAI, Anthropic) and Slack tokens,
#              PEM private key headers
#
# Needs bash 4 or later (associative arrays) and GNU grep.
#
# Known limits, for the private patterns to cover: an absolute path with a space in a
# directory name above its home directory breaks the path in two and is not found; the
# owner named in a public forge remote is not a public pattern's business; an absolute
# path that merely has a directory called home is a false positive; and a binary that
# happens to hold a match is a finding like any other, unless it is an executable read with
# `--binaries personal` (above). Commit messages, author fields and history are not scanned.
#
# Case is handled per pattern, never globally: only the e-mail allow-list and
# the Windows home path ignore it.
#
# Private patterns: one extended regex per line, matched case-sensitively (the
# pattern author controls case with classes such as [Mm]), from the file named
# by $INFERENCE_BRAIN_PRIVACY_PATTERNS or else
# `git config inference-brain.privacyPatterns`. Blank lines and lines starting
# with # are skipped. The file lives outside the repository, and neither its
# patterns nor the matched text are ever printed: findings carry only
# `private:<line number in the pattern file>`. A missing file is a warning, and
# the public patterns still run.
set -euo pipefail
# Bytewise matching: a stray non-UTF-8 byte must not make grep treat a text
# file as binary and skip it.
export LC_ALL=C

die() {
  printf 'privacy-gate: error: %s\n' "$1" >&2
  exit 2
}

warn() {
  printf 'privacy-gate: warning: %s\n' "$1" >&2
}

usage() {
  printf 'usage: %s [--root DIR] [--staged] [--binaries all|personal]\n' "${0##*/}" >&2
  exit 2
}

root=
staged=0
binaries=all
# The shortest run of printable bytes that counts as a string in an executable.
binary_min_run=8
while (($#)); do
  case $1 in
    --root)
      (($# >= 2)) || usage
      root=$2
      shift 2
      ;;
    --staged)
      staged=1
      shift
      ;;
    --binaries)
      (($# >= 2)) || usage
      case $2 in
        all | personal) binaries=$2 ;;
        *) usage ;;
      esac
      shift 2
      ;;
    *) usage ;;
  esac
done
[[ -n $root ]] || root=$(dirname "${BASH_SOURCE[0]}")/..
root=$(cd "$root" 2>/dev/null && pwd) || die "root is not a directory"
git -C "$root" rev-parse --is-inside-work-tree >/dev/null 2>&1 || die "root is not inside a git work tree"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
files=$work/files
hits=$work/hits
grep_messages=$work/grep-messages
findings=$work/findings
copies=$work/copies
elf_files=$work/elf-files
raw_notes=$work/raw-notes
names=$work/names
: >"$files"
: >"$findings"
: >"$names"
: >"$elf_files"
: >"$raw_notes"
mkdir "$copies"
# copy_names[N] is the path whose text is in $copies/N: a symlink's target, or a staged blob.
copy_names=()
# copy_offsets[N] is the file whose line K holds the byte offset of line K of $copies/N, for the
# printable strings of an executable; a finding in such a copy is reported as `@OFFSET`.
copy_offsets=()
# The file list the next scan() reads, and the file it writes its findings to: the main list and
# the findings by default (scan_out is set where raw_findings is).
scan_files=$files
elf_count=0
# name_list[N-1] is the path on line N of $names, so that its name is scanned like a file.
name_list=()
# name_index[PATH] is N for the PATH on line N of $names, and name_matches[N] is what the
# patterns matched in that name, one match per line, so that every finding which prints the
# path can print it with all of that masked.
declare -A name_index name_matches
# One record per finding, `N<TAB>line<TAB>id` (line is `name` for a finding in the name),
# turned into output at the end, when every match in every name is known.
raw_findings=$work/raw-findings
: >"$raw_findings"
scan_out=$raw_findings
count=0

# next_copy PATH [LIST]: reserve $copies/N for text that is scanned and reported as PATH, and
# add it to LIST (default: the main file list). Sets $copy.
next_copy() {
  copy=$copies/${#copy_names[@]}
  copy_names+=("$1")
  printf '%s\0' "$copy" >>"${2:-$files}"
}

# is_elf FILE: whether FILE starts with the ELF magic number, a compiled executable or library.
is_elf() {
  local magic=
  IFS= read -r -d '' -n 4 magic <"$1" 2>/dev/null || true
  [[ $magic == $'\x7f'ELF ]]
}

# elf_view PATH FILE: the printable strings of the executable FILE (runs of $binary_min_run or
# more bytes in 0x20-0x7e), one per line in a copy that is scanned and reported as PATH, with the
# byte offset of each kept beside it.
elf_view() {
  local runs=$work/runs index
  next_copy "$1" "$elf_files"
  index=$((${#copy_names[@]} - 1))
  grep -abo -E -e "[ -~]{$binary_min_run,}" -- "$2" >"$runs" || [[ $? -eq 1 ]] || die "cannot read $1"
  cut -d: -f1 "$runs" >"$work/offsets.$index"
  cut -d: -f2- "$runs" >"$copy"
  copy_offsets[index]=$work/offsets.$index
  elf_count=$((elf_count + 1))
}

# note_name PATH: the name of PATH is scanned as well as its text. A newline in a name
# becomes a space, so that every name keeps its own line.
note_name() {
  local name=${1//$'\n'/ }
  name_list+=("$name")
  name_index["$1"]=${#name_list[@]}
  printf '%s\n' "$name" >>"$names"
}

# The scannable paths of the working tree, relative to the root.
list_tree() {
  local path target
  git -C "$root" ls-files -co --exclude-standard -z >"$work/listing" || die "git ls-files failed"
  while IFS= read -r -d '' path; do
    if [[ -L $root/$path ]]; then
      # Scan the link's target text, from a file of its own.
      target=$(readlink -- "$root/$path") || die "cannot read the link $path"
      note_name "$path"
      next_copy "$path"
      printf '%s\n' "$target" >"$copy"
    elif [[ -f $root/$path ]]; then
      note_name "$path"
      # Only a regular file is the lockfile: a link of that name is scanned like any other.
      [[ ${path##*/} == Cargo.lock ]] && continue
      if [[ $binaries == personal ]] && is_elf "$root/$path"; then
        elf_view "$path" "$root/$path"
      else
        printf '%s\0' "$path" >>"$files"
      fi
    elif [[ -d $root/$path ]]; then
      # A submodule: a commit id, not text, but its path is a name like any other.
      note_name "$path"
      continue
    else
      continue
    fi
    count=$((count + 1))
  done <"$work/listing"
}

# The staged blob of every path the next commit adds or changes. A path the commit deletes
# has no content, and a submodule (mode 160000) is a commit id, not text, though its path
# is a name. Run with --no-renames, so that a renamed file is listed under its new name only.
list_staged() {
  local meta path mode hash
  git -C "$root" diff --cached --raw --no-abbrev --no-renames --diff-filter=d -z \
    >"$work/listing" || die "git diff --cached failed"
  while IFS= read -r -d '' meta && IFS= read -r -d '' path; do
    # ":<old mode> <new mode> <old hash> <new hash> <status>"
    read -r _ mode _ hash _ <<<"$meta"
    note_name "$path"
    [[ $mode == 160000 ]] && continue
    [[ $mode != 120000 && ${path##*/} == Cargo.lock ]] && continue
    if [[ $binaries == personal && $mode != 120000 ]]; then
      git -C "$root" cat-file blob "$hash" >"$work/blob" || die "cannot read the staged blob of $path"
      if is_elf "$work/blob"; then
        elf_view "$path" "$work/blob"
        count=$((count + 1))
        continue
      fi
    fi
    next_copy "$path"
    git -C "$root" cat-file blob "$hash" >"$copy" || die "cannot read the staged blob of $path"
    count=$((count + 1))
  done <"$work/listing"
}

if ((staged)); then
  list_staged
else
  list_tree
fi
[[ -s $names ]] && printf '%s\0' "$names" >>"$files"
cd "$root"

# A file with a NUL byte is also scanned with the NULs taken out (see the header). Which files
# have one is asked of grep itself, in one pass; a grep without PCRE cannot be asked, and then
# every file is copied. The copy is reported under the original path, and a NUL is the only
# byte it loses, so its line numbers are the file's.
add_nul_free_copies() {
  local with_nul=$work/with-nul source shown
  [[ -s $files ]] || return 0
  xargs -0 sh -c 'grep -laPZ -e "\\x00" -- "$@"; [ "$?" -le 1 ]' sh <"$files" \
    >"$with_nul" 2>/dev/null || cp -- "$files" "$with_nul"
  while IFS= read -r -d '' source; do
    [[ $source == "$names" ]] && continue
    shown=$source
    [[ $source == "$copies"/* ]] && shown=${copy_names[${source##*/}]}
    next_copy "$shown"
    tr -d '\0' <"$source" >"$copy" || die "cannot read $shown"
  done <"$with_nul"
}
add_nul_free_copies

# matches TEXT REGEX CASE: whether TEXT matches the extended regex REGEX, ignoring case
# when CASE is `any`. The option is on for this one test only, so no other comparison in
# the script is affected by it.
matches() {
  local found=1
  [[ $3 == any ]] && shopt -s nocasematch
  [[ $1 =~ $2 ]] && found=0
  shopt -u nocasematch
  return "$found"
}

# scan ID REGEX ALLOW CASE
# Record a finding `path:line: ID` for every match of REGEX unless the matched text
# satisfies ALLOW (a regex, empty for none). CASE is `exact` or `any`; it applies to
# REGEX and ALLOW alike. The -a option reads a file with NUL bytes as text, so that
# grep never skips one with a "binary file matches" notice nobody sees.
scan() {
  local id=$1 regex=$2 allow=$3 case_mode=$4 path rest line index options=-HnoaE
  [[ $case_mode == any ]] && options=-HnoaEi
  [[ -s $scan_files ]] || return 0
  # sh -c turns "no match" (grep exit 1) into success, so a nonzero exit from
  # xargs means grep itself failed. grep's messages are kept, not discarded.
  xargs -0 sh -c 'grep "$@"; [ "$?" -le 1 ]' sh "$options" --null -e "$regex" -- \
    <"$scan_files" >"$hits" 2>"$grep_messages" || die "grep failed while scanning for $id"
  if [[ -s $grep_messages ]]; then
    # A private pattern must not leak through grep's wording, so only its line is named.
    if [[ $id == private:* ]]; then
      printf 'privacy-gate: %s warning: grep warned about this pattern (message withheld)\n' "$id" >&2
    else
      printf 'privacy-gate: %s warning: %s\n' "$id" "$(head -n 1 "$grep_messages")" >&2
    fi
  fi
  while IFS= read -r -d '' path && IFS= read -r rest; do
    # A placeholder home that follows another home in the same path is not a placeholder: the
    # allow-list's directory prefix would swallow the real one (/home/<name>/home/me).
    if [[ -n $allow && ${rest#*:} != */home/*/home/* ]] && matches "${rest#*:}" "$allow" "$case_mode"; then
      continue
    fi
    if [[ $path == "$names" ]]; then
      printf '%s\tname\t%s\n' "${rest%%:*}" "$id" >>"$raw_findings"
      name_matches[${rest%%:*}]+=${rest#*:}$'\n'
      continue
    fi
    line=${rest%%:*}
    if [[ $path == "$copies"/* ]]; then
      index=${path##*/}
      path=${copy_names[index]}
      [[ -z ${copy_offsets[index]-} ]] || line=@$(sed -n "${line}p" "${copy_offsets[index]}")
    fi
    [[ $id == email && ${path##*/} == THIRD-PARTY-NOTICES.txt ]] && continue
    printf '%s\t%s\t%s\n' "${name_index["$path"]}" "$line" "$id" >>"$scan_out"
  done <"$hits"
}

# An e-mail address, and the SSH remote forms that look like one. A `:path` or `/path` after
# the host belongs to the match, so that `git@github.com:o/r.git` can be told from an
# address that merely has a colon after it. What the match is allowed to be:
#   - the reserved addresses and domains; a TLD arm anchors at the `@` and takes no `:` or `/`
#     in the host, so an address with `:x.test` after its host is not a `.test` address
#   - the `git` account of a public forge or an RFC 2606 example host, with a repository path:
#     `git@github.com:o/r.git`, `ssh://git@github.com/o/r.git`. A self-hosted forge's name
#     is as personal as an address, and a bare `git@host` names no repository: both are found
#   - an image name with a density suffix (icon@2x.png)
email_regex='(ssh://)?[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+[.][A-Za-z]{2,}([:/][A-Za-z0-9._/~-]+)?'
after_host='([:/][^:]*)?$'
forges='(github[.]com|gitlab[.]com|bitbucket[.]org|codeberg[.]org|([a-z0-9-]+[.])*example[.](com|net|org))'
repository='[A-Za-z0-9._~-]+/[A-Za-z0-9._/~-]+'
email_allowed="^noreply@anthropic[.]com$after_host"
email_allowed+="|@users[.]noreply[.]github[.]com$after_host"
email_allowed+="|@([a-z0-9-]+[.])*example[.](com|net|org)$after_host"
email_allowed+="|@[^:/@]*[.](test|example|invalid|localhost)$after_host"
email_allowed+="|^git@$forges:$repository\$"
email_allowed+="|^ssh://git@$forges(:[0-9]+)?/$repository\$"
email_allowed+='|@[0-9]+([.][0-9]+)?x[.](png|jpe?g|gif|webp|svg|avif|ico)$'
scan email "$email_regex" "$email_allowed" any
# The executables (--binaries personal) are read as strings, and the e-mail and the token shapes
# are only counted there: noted, not a finding.
scan_elf() { # scan_elf OUT ID REGEX ALLOW CASE: scan() over the strings of the executables
  local out=$1 saved_files=$scan_files saved_out=$scan_out
  shift
  scan_files=$elf_files scan_out=$out
  scan "$@"
  scan_files=$saved_files scan_out=$saved_out
}
scan_elf "$raw_notes" email "$email_regex" "$email_allowed" any

# A Linux home path is matched case-sensitively, from the start of an absolute path (or URL
# path) down to /home/<name>, however many directories lie above it: file:///home/me,
# //home/me and /mnt/backup/home/me are homes. A relative path (src/home/lib.rs, ./home/x,
# ~/home/x) is a directory of the repository, not a home, so the path must start at a token
# boundary. An absolute path that merely has a `home` directory is a false positive, which
# costs little; a missed home would leak a name. A Windows home path ignores case.
home_name='[A-Za-z0-9._-]+'
unix_start='(^|[^A-Za-z0-9._~/-])'
unix_home="${unix_start}(/+$home_name)*/+home/$home_name"
unix_home_allowed="^[^/]?(/+$home_name)*/+home/(me|someone|user)[.]*\$"
windows_home="[A-Za-z]:[\\\\/]+users[\\\\/]+$home_name"
windows_home_allowed='^[A-Za-z]:[\\/]+users[\\/]+(me|someone|user)[.]*$'
scan home-path "$unix_home" "$unix_home_allowed" exact
scan home-path "$windows_home" "$windows_home_allowed" any
scan_elf "$raw_findings" home-path "$unix_home" "$unix_home_allowed" exact
scan_elf "$raw_findings" home-path "$windows_home" "$windows_home_allowed" any

token_regex='ghp_[A-Za-z0-9]{20,}|github[_]pat_|(^|[^A-Za-z0-9])sk-(ant-|proj-)?[A-Za-z0-9_-]{20,}|hf_[A-Za-z0-9]{20,}|xox[baprs]-'
key_regex='-----BEGIN [A-Z ]*PRIVATE KEY-----'
scan secret "$token_regex|$key_regex" '' exact
scan_elf "$raw_notes" secret "$token_regex" '' exact
scan_elf "$raw_findings" secret "$key_regex" '' exact

# Private patterns, from outside the repository.
patterns=${INFERENCE_BRAIN_PRIVACY_PATTERNS:-}
if [[ -z $patterns ]]; then
  patterns=$(git -C "$root" config --type=path --get inference-brain.privacyPatterns 2>/dev/null || true)
fi
private_count=0
if [[ -z $patterns ]]; then
  warn "no private pattern file configured (INFERENCE_BRAIN_PRIVACY_PATTERNS or git config inference-brain.privacyPatterns); public patterns only"
elif [[ ! -f $patterns || ! -r $patterns ]]; then
  warn "private pattern file is missing or unreadable ($patterns); public patterns only"
else
  private_regex=()
  private_line=()
  invalid=0
  number=0
  while IFS= read -r regex || [[ -n $regex ]]; do
    number=$((number + 1))
    regex=${regex%$'\r'}
    [[ $regex =~ ^[[:space:]]*(#|$) ]] && continue
    status=0
    grep -qE -e "$regex" /dev/null 2>/dev/null || status=$?
    if ((status == 2)); then
      printf 'privacy-gate: error: private:%d is not a valid regular expression\n' "$number" >&2
      invalid=1
    elif grep -qE -e "$regex" <<<'' 2>/dev/null; then
      printf 'privacy-gate: error: private:%d matches the empty string and would flag every line\n' "$number" >&2
      invalid=1
    else
      private_regex+=("$regex")
      private_line+=("$number")
    fi
  done <"$patterns"
  ((invalid == 0)) || exit 2
  private_count=${#private_regex[@]}
  for ((i = 0; i < private_count; i++)); do
    scan "private:${private_line[i]}" "${private_regex[i]}" '' exact
    scan_elf "$raw_findings" "private:${private_line[i]}" "${private_regex[i]}" '' exact
  done
fi

# masked_name N: sets $masked to the name N with the text the patterns matched in it replaced
# by `***`. A private pattern's match is never printed, and nor is any other. The longest
# match goes first, so that one inside another does not leave the rest of the longer one
# showing. Each name is worked out once.
declare -A masked_cache
masked_name() {
  local match
  if [[ -n ${masked_cache[$1]+set} ]]; then
    masked=${masked_cache[$1]}
    return
  fi
  masked=${name_list[$1 - 1]}
  if [[ -n ${name_matches[$1]-} ]]; then
    while IFS= read -r match; do
      [[ -z $match ]] || masked=${masked//"$match"/***}
    done < <(printf '%s' "${name_matches[$1]}" | awk '{ print length($0) "\t" $0 }' | sort -rn | cut -f2-)
  fi
  masked_cache[$1]=$masked
}

# Every path in the output, in a finding of its content as well as of its name, is masked.
while IFS=$'\t' read -r index line id; do
  masked_name "$index"
  printf '%s:%s: %s\n' "$masked" "$line" "$id" >>"$findings"
done <"$raw_findings"

# What was seen in an executable and is not a finding there, counted per file and shape.
if [[ -s $raw_notes ]]; then
  while read -r number index id; do
    masked_name "$index"
    printf 'privacy-gate: note: %s: %d %s-shaped string(s) in an executable, not a finding with --binaries personal\n' \
      "$masked" "$number" "$id" >&2
  done < <(cut -f1,3 "$raw_notes" | sort | uniq -c | awk '{ print $1, $2, $3 }')
fi

if [[ -s $findings ]]; then
  sort -u "$findings" >"$work/sorted"
  cat "$work/sorted"
  printf 'privacy-gate: %d finding(s)\n' "$(wc -l <"$work/sorted")" >&2
  exit 1
fi
if ((elf_count)); then
  printf 'privacy-gate: clean (%d files, %d private patterns, %d executables read as strings)\n' \
    "$count" "$private_count" "$elf_count" >&2
else
  printf 'privacy-gate: clean (%d files, %d private patterns)\n' "$count" "$private_count" >&2
fi
