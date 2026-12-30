#!/usr/bin/env bash
# publish.sh <version>: main goes to the draft's commit (aLogs reads the patch notes there), then the draft is published.
set -euo pipefail
tag=v$1
IFS=$'\t' read -r draft commit assets < <(gh release view "$tag" --json isDraft,targetCommitish,assets --jq '[.isDraft, .targetCommitish, ([.assets[].name] | join(","))] | @tsv')
[ "$draft" = true ] || { echo "::error::$tag isn't a draft"; exit 1; }
[ "$assets" = "mirrorsea-$1.zip" ] || { echo "::error::$tag carries '$assets', not the plug-in's zip alone"; exit 1; }
[[ "$commit" =~ ^[0-9a-f]{40}$ ]] || { echo "::error::$tag names no commit but '$commit'"; exit 1; }
git fetch -q origin main "$commit"
# what was put on main since the draft was made isn't in its zip
git merge-base --is-ancestor origin/main "$commit" || { echo "::error::main has moved since this draft was made: run \"New app version\" for an app version main doesn't have yet, else \"Build\" on main, then publish the new draft"; exit 1; }
# what players will download has to be, now, the file that was checked
IFS=$'\t' read -r version file sha < <(git show "$commit:app.json" | jq -r '[.version, .file, .sha256] | @tsv')
there=$(gh api "repos/FishboyAbzu/mirrorsea-studio/releases/tags/v$version" --jq ".assets[] | select(.name == \"$file\") | .digest")
[ "$there" = "sha256:$sha" ] || { echo "::error::Abzu's $file is '$there' now, app.json says sha256:$sha"; exit 1; }
git push origin "$commit:refs/heads/main"
gh release edit "$tag" --draft=false --latest
echo "Published $tag." | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
