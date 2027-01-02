---
name: release
description: Release a new version of Cadence, from the version change to the published packages
argument-hint: "[version]"
disable-model-invocation: true
---

# Release Cadence

Release version `$ARGUMENTS`. If no version is given, look at what was merged since the last tag, suggest one and ask. Starting this skill is permission to merge the release pull request and push its tag, once all that is below holds. It is no permission to merge anything else.

"Release a version" in `README.md` and "Git and releases" in `CLAUDE.md` have the rules. If they differ from this, follow them and say so.

## 1. Before

- `git fetch --tags origin`. The tag and the version must not exist yet.
- List what was merged: `git log --first-parent --oneline "$(git describe --tags --abbrev=0 origin/main)"..origin/main`. Stop if there is nothing.
- List open pull requests. If one seems meant for this version, ask before going on without it.

## 2. Change the version

On a branch `release-<version>` from `origin/main`:

| File | Change |
| --- | --- |
| `Cargo.toml` | `version` |
| `Cargo.lock` | Run `cargo check`. Only the version of `cadence` may change |
| `packaging/arch/PKGBUILD` | `pkgver`, and `pkgrel=1` |
| `packaging/rpm/cadence.spec` | `Version`, and an entry at the top of `%changelog` |
| `packaging/debian/changelog` | An entry at the top, with the date from `date -R` |

Both changelogs get the same points, in the style of earlier ones: what a user notices, one line each, and a warning if earlier versions cannot read something afterwards. Leave out changes that only concern development.

Run `just check` and `just test --locked`, and look at the whole diff. Commit as `Set the version to <version>`, push, and open the pull request `Release <version>` with the same points and the numbers of their pull requests.

## 3. Merge

Wait in the background until **all** of these have passed on the latest commit: `check`, `Flatpak sources`, `Flatpak`, `RPM`, `Debian`, `Arch Linux`, `NixOS`, and `Install on` for `ubuntu:24.04`, `debian:13` and `archlinux:latest`. The last three only appear once the packages are built, so a list without them is not complete, and `gh pr checks --watch` can end too early. A cancelled check has not passed. Never cancel a build.

If one fails, read its log. Run it again if the network was at fault. Otherwise stop and report.

A wait that has ended does not mean that the checks have passed. Read the result of each yourself, and only then merge, with a separate command: `gh pr merge --merge --match-head-commit <commit>`. Never put the check, the merge and the tag into one script, as a mistake in its conditions publishes a version that was not checked.

## 4. Tag

The tag is what publishes, and a published version cannot be taken back. If it was pushed too early, delete it on GitHub at once: the release job fails without it. Wait for that run to end before pushing the tag again.

Check first that the merge commit is on `origin/main` and that `Cargo.toml` has the version there. Then tag that commit, not whatever is checked out:

```sh
git fetch origin
git tag v<version> <merge commit>
git push origin v<version>
```

## 5. After

Wait for the `Packages` run of the tag. The release is done once `gh release view v<version>` shows a `.flatpak`, an `.rpm`, a `.deb`, a `.pkg.tar.zst` and `SHA256SUMS`. Until then, say that it is not. Report the link of the release, and what was left out or went wrong.
