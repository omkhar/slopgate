#!/usr/bin/env bash
# audit.sh SLOPGATE: compare the gate of each repository in REPOSITORIES with the template in consumer/.
# Run it in a full clone of main.
# The log is public, so a repository is named by its place in the list.
set -euo pipefail
slopgate=$1
oldest=21dc7da1c57fd2922facfeaee9fcd43b283985e3 # v2.0.0
oldest_for_action=3b0ce5850a0d1a925780f784312ff0b10a225633 # v2.1.0, the first version that guards the action
# A release that is two weeks old is the oldest from then on: Dependabot waits five days, and the rest is for a person.
due="$(git for-each-ref --merged=HEAD --sort=-version:refname --format='%(creatordate:unix) %(refname)' 'refs/tags/v*' |
  awk -v latest="$(date --date='14 days ago' +%s)" '$1 <= latest && !found && $2 ~ /\/v[0-9.]+$/ { print $2; found = 1 }')"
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

action() { # get the action from the archive that a runner downloads, where it must be one regular file
  local folder='*/.github/actions/slopgate' path=.github/actions/slopgate/action.yml names types
  # The folder holds this one file in git too, not only in the archive.
  names="$(api "${api_path}/contents/${path%/*}?ref=${head}" --jq 'map("\(.type) \(.name)") | join(",")')" &&
    [[ "${names}" == "file action.yml" ]] &&
    api "${api_path}/tarball/${head}" >"${work}/archive" &&
    types="$(archive --list --verbose "${folder}" | cut -c1)" && [[ "${types}" == $'d\n-' ]] &&
    archive --extract --to-stdout "${folder}/action.yml" >"${work}/action.yml" &&
    # The archive of another commit can differ, unless this one holds the bytes that git holds.
    api "${api_path}/contents/${path}?ref=${head}" --header "Accept: application/vnd.github.raw" >"${work}/action.raw" &&
    cmp --silent "${work}/action.raw" "${work}/action.yml"
}

archive() {
  tar --gzip --file="${work}/archive" --wildcards --no-wildcards-match-slash "$@" 2>/dev/null
}

same() { # same TEMPLATE FILE: they differ only in versions and runners
  "${slopgate}" same-workflow "$1" "$2" 2>/dev/null
}

released() { # released FILE: its version of actions/checkout is the release that the comment names
  local pin version commit
  read -r pin version < <(sed -nE 's/^.* actions\/checkout@([0-9a-f]{40}) +# *(v[0-9.]+)\r?$/\1 \2/p' "$1") &&
    commit="$(api "repos/actions/checkout/commits/tags/${version}" --jq .sha)" && [[ "${commit}" == "${pin}" ]]
}

supported() { # supported OLDEST FILE: its version of slopgate is supported, OLDEST or later, and not before the release that is due
  local pin
  pin="$(sed -nE 's/^.* omkhar\/slopgate@([0-9a-f]{40}).*$/\1/p' "$2")"
  git merge-base --is-ancestor "$1" "${pin}" 2>/dev/null &&
    git merge-base --is-ancestor "${due:-$1}" "${pin}" 2>/dev/null &&
    git merge-base --is-ancestor "${pin}" HEAD 2>/dev/null
}

intact() {
  local gate="${work}/workflow.yml" oldest_here="${oldest}"
  workflow || return 1
  if same consumer/slopgate.yml "${gate}"; then
    gate="${work}/action.yml" oldest_here="${oldest_for_action}"
    action && same consumer/action.yml "${gate}" || return 1
  else
    # The form before v2.1.0. Remove it when each repository has the action.
    same consumer/workflow-only.yml "${gate}" || return 1
  fi
  released "${gate}" && supported "${oldest_here}" "${gate}"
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
