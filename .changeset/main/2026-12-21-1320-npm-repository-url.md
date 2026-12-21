# fix(release): name the GitHub repository in the npm packages

- **Date:** 2026-12-21 13:20
- **Commit:** this one
- **Area:** The published packages' `package.json`

## Problem

The first npm publish from GitHub failed with E422 on `@macroforge/core`: npm refused the provenance
because `repository.url` named GitLab.

## Cause

npm requires `repository.url` to match the repository whose workflow signed the provenance.

## Introduced

`379620155` (2026-10-30, "ci(github): verify, release and mirror through GitHub alongside GitLab")
added a GitHub release while every package named GitLab, which was correct for the GitLab release.

## Fix

`repository.url` names GitHub. npm will now refuse a release published from GitLab for the same
reason.

## Verified

Each of the eight manifests parses and names the URL npm said it expected. The publish itself runs
only for a tag.
