#!/usr/bin/env bash
# Replaces branch $1 with the files of folder $2, so a run's logs can be read without signing in.
set -euo pipefail
branch=$1
cd "$2"
git init --quiet --initial-branch "$branch"
git config user.name github-actions
git config user.email 41898282+github-actions[bot]@users.noreply.github.com
git add --all
git commit --quiet --message "Logs of run $GITHUB_RUN_ID for $GITHUB_SHA"
git push --quiet --force "https://x-access-token:$TOKEN@github.com/$GITHUB_REPOSITORY.git" "$branch"
