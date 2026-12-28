#!/usr/bin/env bash
# audit.sh SLOPGATE: compare the gate of each repository in REPOSITORIES with the template in consumer/.
# Run it in a full clone of main.
# The log is public, so a repository is named by its place in the list.
set -euo pipefail
slopgate=$1
oldest=21dc7da1c57fd2922facfeaee9fcd43b283985e3 # v2.0.0
work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT

api() { # an error of gh can name the repository
  gh api "$@" 2>/dev/null
}

workflow() { # get the gate workflow, which must be a regular file
  local path=.github/workflows/slopgate.yml mode
  mode="$(api "${api_path}/git/trees/${head}?recursive=1" --jq ".tree[] | select(.path == \"${path}\") | .mode")" &&
    [[ "${mode}" == 100644 ]] &&
    api "${api_path}/contents/${path}?ref=${head}" --header "Accept: application/vnd.github.raw" >"${work}/workflow.yml"
}

same() { # same TEMPLATE FILE: they differ only in versions and runners
  "${slopgate}" same-workflow "$1" "$2" 2>/dev/null
}

released() { # released FILE: its version of actions/checkout is the release that the comment names
  local pin version commit
  read -r pin version < <(sed -nE 's/^.* actions\/checkout@([0-9a-f]{40}) +# *(v[0-9.]+)\r?$/\1 \2/p' "$1") &&
    commit="$(api "repos/actions/checkout/commits/tags/${version}" --jq .sha)" && [[ "${commit}" == "${pin}" ]]
}

supported() { # supported OLDEST FILE: its version of slopgate is supported, OLDEST or later
  local pin
  pin="$(sed -nE 's/^.* omkhar\/slopgate@([0-9a-f]{40}).*$/\1/p' "$2")"
  git merge-base --is-ancestor "$1" "${pin}" 2>/dev/null && git merge-base --is-ancestor "${pin}" HEAD 2>/dev/null
}

intact() {
  local gate="${work}/workflow.yml"
  workflow && same consumer/slopgate.yml "${gate}" && released "${gate}" && supported "${oldest}" "${gate}"
}

failed=0
number=0
for repository in ${REPOSITORIES}; do
  number=$((number + 1))
  api_path="repos/${GITHUB_REPOSITORY_OWNER}/${repository}"
  if branch="$(api "${api_path}" --jq .default_branch)" && head="$(api "${api_path}/commits/heads/${branch}" --jq .sha)" && intact; then
    echo "repository ${number}: intact"
  else
    echo "::error::repository ${number}: the gate is missing or cannot be read, differs from consumer/ or uses a version that is not supported"
    failed=1
  fi
done
if ((number == 0)); then
  echo "::error::REPOSITORIES names no repository"
  failed=1
fi
exit "${failed}"
