# Versions and releases

Hyve follows the same versioning and release convention as every Akulav desktop app (Fast Disk Eraser, Fast File Recovery, Akulav Tracker, Hyve, IPTrail, SeePass, Akulav Launcher, Lumen and Tsukimi). The web apps share it too; they just publish no program files.

## Versions

- **[Semantic versioning](https://semver.org/)**: `MAJOR.MINOR.PATCH`. Breaking change (files, settings or command line that no longer work as before) → major; new feature → minor; fix → patch. Plain `X.Y.Z`: no pre-release suffixes.
- **One version file**, the source of truth: `version` in `Cargo.toml`; `Cargo.lock` and `installer/hyve.iss` (`#define AppVersion`) carry it too (CI checks the setup script).
- **`CHANGELOG.md`** in the [Keep a Changelog](https://keepachangelog.com/) layout. Work in progress goes under `## [Unreleased]`; a release turns it into `## [X.Y.Z] - YYYY-MM-DD`, with `### Added`, `### Changed`, `### Fixed`, `### Removed` or `### Security` subsections. The newest release is always at the top.
- **The release commit** is titled `vX.Y.Z: <what changed, in a few words>` and tagged **`vX.Y.Z`**.

## Releasing

1. Bump the version file and move the `[Unreleased]` notes under a new `## [X.Y.Z] - YYYY-MM-DD` heading. `scripts\bump-version.ps1 patch|minor|major` updates `Cargo.toml`, `Cargo.lock` and `installer/hyve.iss` and turns `## [Unreleased]` into the dated heading.
2. Check locally: `bash .github/scripts/version.sh` prints the version, or says what disagrees.
3. Commit as `vX.Y.Z: …`, tag `vX.Y.Z`, push the commit and the tag.

A push to `main` only runs the checks; **the tag is what publishes**. Pushing it runs [`.github/workflows/release.yml`](../.github/workflows/release.yml):

1. [`ci.yml`](../.github/workflows/ci.yml) runs again as a reusable workflow: the checks, then the builds, which leave the release files as artifacts;
2. `version.sh vX.Y.Z` checks that the tag equals the version file and that `CHANGELOG.md` has that version's section, which becomes the release notes;
3. the release must hold exactly the files below, no more and no fewer;
4. **`SHA256SUMS.txt`** is made: the SHA-256 of every release file and of GitHub's two source archives (`hyve-X.Y.Z.zip`, `hyve-X.Y.Z.tar.gz`), downloaded exactly as the release page serves them;
5. `gh release create` publishes "Hyve vX.Y.Z" with the files, `SHA256SUMS.txt` and a downloads list in the notes. GitHub attaches **Source code (zip)** and **Source code (tar.gz)** itself.

### Release files

One file per system, the same file installs and updates:

| File | System |
|---|---|
| `Hyve-setup.exe` | Windows x64: Inno Setup, installs and updates |
| `hyve-linux-x64` | Linux x64: desktop and headless in one file, installs itself |
| `SHA256SUMS.txt` | SHA-256 of each file above and of the source archives |

**These names are API**: installed copies download their file by name and refuse it unless it matches its line in `SHA256SUMS.txt`. Never rename them. (The file keeps the name `SHA256SUMS.txt`, without the version the web apps put in theirs, because installed copies look for exactly that name.)

## Checking a download

```bash
sha256sum -c SHA256SUMS.txt --ignore-missing
```

(On Windows: `Get-FileHash <file> -Algorithm SHA256` and compare with the line in the file.)

## CI

[`ci.yml`](../.github/workflows/ci.yml) runs on every push to `main` and every pull request:

- **Version**: the same in every Akulav repository, `bash .github/scripts/version.sh`.
- **Checks** on Ubuntu 22.04 and Windows: the setup script has the same version, Clippy for the desktop and the headless build with `-D warnings`, tests, and the setup script compiles.
- **Build Windows x64** and **Build Linux x64**: only for a release tag (they take a while). The Linux build is checked to link no GUI libraries, so the same file runs on desktops and servers.
