#!/usr/bin/env bash
# audit.sh SLOPGATE: compare the gate of each repository in REPOSITORIES with the template in consumer/.
# Run it in a full clone of main.
# The log is public and some of the names are not, so a repository is named by its place in the list.
set -euo pipefail
slopgate=$1
oldest=21dc7da1c57fd2922facfeaee9fcd43b283985e3 # v2.0.0
found="$(mktemp)"
trap 'rm -f "${found}"' EXIT

same() { # same TEMPLATE PATH: the file at PATH is the template, apart from versions and runners
  gh api "${contents}/$2?ref=${head}" --header "Accept: application/vnd.github.raw" >"${found}" 2>/dev/null &&
    "${slopgate}" same-workflow "$1" "${found}" 2>/dev/null
}

supported() { # supported OLDEST: the file that was compared last uses a supported version, OLDEST or later
  local pin
  pin="$(sed -nE 's/^.* omkhar\/slopgate@([0-9a-f]{40}).*$/\1/p' "${found}")"
  git merge-base --is-ancestor "$1" "${pin}" 2>/dev/null && git merge-base --is-ancestor "${pin}" HEAD 2>/dev/null
}

intact() {
  same consumer/slopgate.yml .github/workflows/slopgate.yml && supported "${oldest}"
}

failed=0
number=0
for repository in ${REPOSITORIES}; do
  echo "::add-mask::${repository}"
  number=$((number + 1))
  contents="repos/${GITHUB_REPOSITORY_OWNER}/${repository}/contents"
  if head="$(gh api "repos/${GITHUB_REPOSITORY_OWNER}/${repository}/commits/HEAD" --jq .sha 2>/dev/null)" && intact; then
    echo "repository ${number}: intact"
  else
    echo "::error::repository ${number} of AUDIT_REPOSITORIES: the gate is missing, differs from consumer/ or uses a version that is not supported"
    failed=1
  fi
done
if ((number == 0)); then
  echo "::error::AUDIT_REPOSITORIES names no repository"
  failed=1
fi
exit "${failed}"
