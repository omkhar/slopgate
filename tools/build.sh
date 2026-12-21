#!/usr/bin/env bash
# Build slopgate and the analysers that the checkout in the current folder needs.
#
#     tools/build.sh OUT [all]
#
# OUT is an absolute folder for what is built. With "all", every analyser is built.
# The paths go to GITHUB_OUTPUT as bin=, deadcode= and vulture=.
# An analyser that does not build is left out, and slopgate then matches its language by name.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="$1"
want="${2:-}"

needs() {
  [[ "${want}" == "all" || -n "$(git ls-files "$1" | head -n 1)" ]]
}

mkdir -p "${out}"
(cd "${here}" && cargo build --release --locked --quiet --target-dir "${out}/target")
echo "bin=${out}/target/release/slopgate" >>"${GITHUB_OUTPUT}"

if needs '*.go'; then
  if (cd "${here}/tools" && go build -o "${out}/deadcode" golang.org/x/tools/cmd/deadcode); then
    echo "deadcode=${out}/deadcode" >>"${GITHUB_OUTPUT}"
  else
    echo "::notice::slopgate: deadcode did not build, so Go is matched by name"
  fi
fi

if needs '*.py'; then
  # -I keeps the checkout off the module path: a venv.py in a pull request must not run here.
  if python3 -I -m venv "${out}/venv" &&
    "${out}/venv/bin/pip" install --quiet --require-hashes --requirement "${here}/tools/requirements.txt"; then
    echo "vulture=${out}/venv/bin/vulture" >>"${GITHUB_OUTPUT}"
  else
    echo "::notice::slopgate: vulture did not install, so Python is matched by name"
  fi
fi
