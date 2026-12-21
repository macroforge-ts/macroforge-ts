# fix(ci): give the restored home cache back to the container's root

- **Date:** 2026-12-21 01:49
- **Commit:** `de4201b44`
- **Area:** `.github/actions/ci-image`

## Problem

On GitHub, `mf verify --check` failed at its first step whenever the home cache was restored:
`cargo deny` could not update the RustSec database because git reported dubious ownership of
`/root/.cargo/advisory-dbs`. A run that started without a cache passed the step.

## Cause

`ci.yml` hands the container's home to the runner user before saving it, so the cache action can
read it. A restored home kept that owner, while git runs as root in the container and refuses a
repository another user owns. `run-in-image.sh` marks only `/work` as safe.

## Introduced

- `379620155` (2026-10-30, "ci(github): verify, release and mirror through GitHub alongside GitLab")
  added the handover to the runner user with nothing to reverse it on restore.
- `eb934a0e0` (2026-12-13, "feat(verify): check each Cargo lockfile with cargo-deny before
  building") put the first git repository that verification updates into that home.

## Fix

The `ci-image` action gives the home to root after restoring it, before any container mounts it.

## Verified

In an `ubuntu:noble` container with git 2.43.0 and the environment `run-in-image.sh` sets, resetting
and fetching a clone of the advisory database succeeded while root owned it, failed with the same
error once uid 1001 did, and succeeded again after `chown -R 0:0`.
