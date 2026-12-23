# Releasing Drift

One version, one tag and one release page for Windows, macOS and Linux. The version is in one place:
`version` under `[workspace.package]` in `Cargo.toml`.

| File | Made on | By |
| --- | --- | --- |
| `Drift-<version>-Setup.exe` | Windows | `scripts/package-windows.ps1` |
| `Drift-<version>-Portable.exe` | Windows | `scripts/package-windows.ps1` |
| `Drift-<version>-Mac.dmg` | a Mac | `scripts/package-macos.sh` |
| `drift_<version>_amd64.deb` | Linux | `scripts/package-linux.sh` |
| `Drift-<version>-linux-x86_64.tar.gz` | Linux | `scripts/package-linux.sh` |

Those five files are the whole release.

## The steps

1. **Set the version** in `Cargo.toml`, run `cargo check` so `Cargo.lock` follows, commit, and push
   `main`. Everything below is built from that one commit.
2. **Test and build on each system**, all from the same commit. They don't depend on each other.
   - Windows: `cargo test --release -p drift-windows -p drift-mcp -p drift-sync`, then
     `pwsh scripts/package-windows.ps1`. It empties `dist/` first, so run it before the other files
     are brought there. Try the installer: a silent upgrade, an uninstall and a reinstall.
   - macOS: `cargo test --release -p drift-macos -p drift-mcp -p drift-sync`, then
     `scripts/package-macos.sh`. Open the app out of the disk image.
   - Linux: `cargo test --release -p drift-linux -p drift-mcp -p drift-sync`, then
     `scripts/package-linux.sh`, on the oldest system the packages are meant for. Install the `.deb`
     over the last version.
3. **Bring the Mac and Linux files** into `dist/` on the Windows PC, and check their SHA-256 against
   what the Mac and the Linux computer say.
4. **Publish**: tag the commit `v<version>`, and make the release `Drift <version>` with the five
   files. The notes say which file is for whom, what's new, and what each system needs. Until the Mac
   app is notarised they also say that macOS stops it the first time, and where Open Anyway is.
5. **Tell the copies that are out there, last**: `pwsh scripts/write-update.ps1` writes and signs
   `update.json`. Commit and push it once the files can be downloaded.
6. **Check** each system: that a copy of the last version is offered the new one, and takes it.

## What update.json tells whom

- **Windows** reads `version`, `setup`, `portable` and `signature`, and passes over the rest. Those
  mustn't move or change shape: every Windows copy already out there reads them.
- **Linux** reads only the part called `linux-x86_64`, which has its own version and signature. A
  release without Linux files leaves that part as it was.
- **macOS** reads only the part called `macos`, which works the same way: its own version and signature,
  over the disk image. Copies up to 1.12.0 read nothing, and are replaced by hand.

If one system has to be left out of a release, leave its files out and say so in the notes. Never put
up a file built from another commit under the same version.
