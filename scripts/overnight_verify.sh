#!/usr/bin/env bash
# A full re-verify of every title in catalogue/electron.json, meant to run overnight.
#
#   scripts/overnight_verify.sh           clear every disc result, run `electron-menu verify`, write a report
#   DRY=1 scripts/overnight_verify.sh     only say what it would do (changes nothing)
#
# `verify` only runs titles that have no result, so a title that passed once keeps its result however
# much the shim changes later. This clears the card ("disc") results of every title and every disc
# image so they are all run again from a card built with the current emulator. The tape results are
# kept (the tape runs do not use the shim). It takes about two hours and uses up to 8 threads.
#
# Before: the catalogue is copied to /tmp/menu-run/catalogue.before.json (git has the committed one).
# During: the log is /tmp/menu-run/overnight.log (one line per title as it finishes).
# After:  /tmp/menu-run/overnight_report.txt lists what changed; nothing is committed. To throw the
#         new results away: `git checkout catalogue/electron.json`.
set -euo pipefail
cd "$(dirname "$0")/.."

OUT=/tmp/menu-run
mkdir -p "$OUT"
LOG="$OUT/overnight.log"
BEFORE="$OUT/catalogue.before.json"
REPORT="$OUT/overnight_report.txt"
CAT=catalogue/electron.json

python3 - "$CAT" <<'PY'
import json, sys, collections
d = json.load(open(sys.argv[1]))
n = sum(1 for t in d['titles'] if t.get('tape_result'))
print(f"{len(d['titles'])} titles ({n} with a tape result) and {len(d['discs'])} disc images in the catalogue")
print("disc results now:", dict(collections.Counter((t.get('disc_result') or {}).get('result') for t in d['titles'])))
PY

if [ "${DRY:-}" = 1 ]; then
  echo "DRY run: would build, test, back up the catalogue, clear the disc results and verify (log: $LOG)"
  exit 0
fi

if [ -n "$(git status --porcelain -- src catalogue Cargo.toml Cargo.lock)" ]; then
  echo "warning: uncommitted changes in src/ or catalogue/ (they will be in the run)" >&2
fi

echo "== $(date) building and testing"
cargo build --release
cargo test --release 2>&1 | grep -E "^test result|FAILED|panicked" | sort | uniq -c | head
test -f roms/eswmmfs.rom || { echo "roms/eswmmfs.rom is missing (scripts/fetch_mmfs.sh)" >&2; exit 1; }

cp "$CAT" "$BEFORE"
python3 - "$CAT" <<'PY'
import json, sys
p = sys.argv[1]
d = json.load(open(p))
for t in d['titles']:
    t.pop('disc_result', None)
    t.pop('disc_similarity', None)
for t in d['discs']:
    t.pop('disc_result', None)
    t.pop('disc_similarity', None)
open(p, 'w').write(json.dumps(d, indent=2) + "\n")
PY

echo "== $(date) verifying (log: $LOG)"
: > "$LOG"
# caffeinate keeps the Mac awake while it runs; nice leaves the machine usable.
set +e
caffeinate -i nice -n 10 ./target/release/electron-menu verify 2>&1 | tee -a "$LOG"
STATUS=${PIPESTATUS[0]}
set -e
echo "== $(date) verify finished (exit $STATUS)"

python3 - "$BEFORE" "$CAT" "$REPORT" <<'PY'
import json, sys, collections
before, after, out = (json.load(open(sys.argv[1])), json.load(open(sys.argv[2])), sys.argv[3])
OK = ('running', 'waiting')

def verdict(t):
    r = (t.get('disc_result') or {}).get('result')
    return r

lines = []
for kind in ('titles', 'discs'):
    b = {t['id']: t for t in before[kind]}
    a = {t['id']: t for t in after[kind]}
    now = collections.Counter(verdict(t) for t in a.values())
    was = collections.Counter(verdict(t) for t in b.values())
    lines.append(f"== {kind}: {len(a)}")
    lines.append(f"   before {dict(was)}")
    lines.append(f"   after  {dict(now)}")
    worse, better, untried = [], [], []
    for i, t in a.items():
        v, w = verdict(t), verdict(b.get(i, {}))
        tape_ok = kind == 'discs' or (t.get('tape_result') or {}).get('result') in OK
        if v is None:
            untried.append(t['title'])
        elif w in OK and v not in OK:
            worse.append((t['title'], w, v, t.get('disc_similarity'), tape_ok))
        elif w not in OK and v in OK:
            better.append((t['title'], w, v, t.get('disc_similarity')))
    lines.append(f"   went from working to NOT working: {len(worse)} (of which the tape itself fails: {sum(1 for x in worse if not x[4])})")
    for title, w, v, sim, tape_ok in sorted(worse):
        lines.append(f"      {title}: {w} -> {v} (similar {sim}){'' if tape_ok else '  [tape fails too]'}")
    lines.append(f"   went from not working to working: {len(better)}")
    for title, w, v, sim in sorted(better):
        lines.append(f"      {title}: {w} -> {v} (similar {sim})")
    if untried:
        lines.append(f"   not tried (no result): {len(untried)}: {untried[:10]}")
    still = [t['title'] for i, t in a.items()
             if verdict(t) not in OK and verdict(t) is not None and verdict(b.get(i, {})) not in OK]
    lines.append(f"   still not working: {len(still)}")
open(out, 'w').write("\n".join(lines) + "\n")
print("\n".join(lines))
PY
echo "report: $REPORT   (new results are in $CAT, uncommitted)"
