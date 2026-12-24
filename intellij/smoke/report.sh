#!/bin/sh
# Makes a failed weekly run visible: comments on the open issue about it, or opens one.
#
# Usage: report.sh IDE_VERSION RUN_URL
# Needs GH_TOKEN with issues: write, and GITHUB_REPOSITORY.
set -eu

title='The IDE plugin fails in the newest IntelliJ IDEA'
body="The weekly run failed with IntelliJ IDEA ${1:-(its version could not be read)}: $2"

# Only an issue of the workflow itself: anyone can open one with this title.
issue=$(gh api "repos/$GITHUB_REPOSITORY/issues?state=open&creator=github-actions%5Bbot%5D&per_page=100" \
  --jq "[.[] | select(.title == \"$title\")][0].number // empty")
if [ -n "$issue" ]; then
  gh issue comment "$issue" --repo "$GITHUB_REPOSITORY" --body "$body"
else
  gh issue create --repo "$GITHUB_REPOSITORY" --title "$title" --body "$body"
fi
