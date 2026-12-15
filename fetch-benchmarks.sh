#!/usr/bin/env bash
set -euo pipefail
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
dest="$(dirname -- "$root")/vesta-benchmarking"
url=https://github.com/vesta-learning/vesta-benchmarking.git
if [[ ! -e "$dest" ]]; then
  git clone --branch main "$url" "$dest"
else
  [[ -d "$dest/.git" ]] || { echo "Not a benchmark checkout: $dest" >&2; exit 1; }
  case "$(git -C "$dest" remote get-url origin)" in
    "$url"|"${url%.git}"|git@*:vesta-learning/vesta-benchmarking.git) ;;
    *) echo "Unexpected benchmark origin. Refusing to update." >&2; exit 1 ;;
  esac
  [[ "$(git -C "$dest" branch --show-current)" == main ]] || { echo "Switch the benchmark checkout to main first." >&2; exit 1; }
  git -C "$dest" pull --ff-only origin main
fi
printf 'cd %q\nexport VESTA_ROOT=%q\n' "$dest" "$root"
