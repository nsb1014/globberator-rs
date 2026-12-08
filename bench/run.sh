#!/usr/bin/env bash
# Check and render every bench build. Usage: bench/run.sh [OUT_DIR] [name...]
# Writes OUT/<name>/{check.json,side.png,...,<clip> strips} and prints one line per build.
set -u
root="$(cd "$(dirname "$0")/.." && pwd)"
bin="$root/target/release/globberator"
out="${1:-/tmp/gb-bench}"; shift || true
python3 "$root/bench/make.py" "$@" >/dev/null
names=("$@"); [ ${#names[@]} -eq 0 ] && names=($(ls -d "$root"/bench/*/ | xargs -n1 basename))
for n in "${names[@]}"; do
  r="$root/bench/$n/recipe.json"; o="$out/$n"; mkdir -p "$o"
  "$bin" check "$r" --out "$o/build" > "$o/check.json" 2> "$o/check.err"
  status=$(python3 -c "
import json,sys
try: d=json.load(open('$o/check.json'))
except Exception: print('ERROR', open('$o/check.err').read().strip().splitlines()[-1:] ); sys.exit()
g=[x['gate'] for x in d.get('gates',d.get('report',{}).get('gates',[])) if not x.get('pass')]
c=[x['name'] for x in d.get('clips',[])] if isinstance(d.get('clips'),list) else d.get('clips')
t=[x['tag'] for x in d.get('diagnostics',{}).get('thinFeatures',[])]
c=[x.get('name') for x in d.get('diagnostics',{}).get('clips',[])] if isinstance(d.get('diagnostics',{}).get('clips'),list) else d.get('diagnostics',{}).get('clips')
print('pass' if d.get('pass') else 'FAIL', 'failed:',g or '-', 'thin:', t or '-', 'clips:', c)")
  echo "$n: $status"
  "$bin" render "$r" --out "$o" --views side,front,three_quarter >/dev/null 2>>"$o/render.err"
done
