#!/usr/bin/env bash
# draft.sh <version> <commit>: a draft release with dist/mirrorsea-<version>.zip and dist/notes.md, made from that commit.
# Older drafts, and an earlier one of the same version, are replaced by it; a published release never is.
set -euo pipefail
version=$1 commit=$2 tag=v$1 zip=dist/mirrorsea-$1.zip
[ -f "$zip" ]
if [ "$(gh release view "$tag" --json isDraft --jq .isDraft 2> /dev/null || true)" = false ]; then
  echo "::error::$tag is published already: a published version is never changed"; exit 1
fi
# GitHub would release the commit an existing tag names, whatever --target says (the fork came with tags of Abzu's)
tagged=$(git ls-remote origin "refs/tags/$tag" | cut -f1)
if [ -n "$tagged" ] && [ "$tagged" != "$commit" ]; then
  echo "::error::the tag $tag is there already, on $tagged: delete that tag here first (ALOGS.md, Versions)"; exit 1
fi
for old in $(gh release list --limit 50 --json tagName,isDraft --jq '.[] | select(.isDraft) | .tagName'); do
  # only versions up to this one: a newer draft is somebody else's work
  if [ "$(printf '%s\n%s\n' "$old" "$tag" | sort -V | tail -1)" = "$tag" ]; then gh release delete "$old" --yes; fi
done
{ cat dist/notes.md; printf '\n\nFor aLogs: `%s`, sha256 `%s`. It installs Mirrorsea Studio by Abzu from https://github.com/FishboyAbzu/mirrorsea-studio.\n' \
  "$(basename "$zip")" "$(sha256sum "$zip" | cut -d' ' -f1)"; } > dist/release.md
gh release create "$tag" "$zip" --draft --title "Mirrorsea Studio $version" --notes-file dist/release.md --target "$commit"
echo "Draft $tag is ready. It reaches players only once it is published: Actions > Publish, version $version." | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
